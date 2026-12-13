package com.rustplorer.browser

import android.annotation.SuppressLint
import android.app.DownloadManager
import android.content.Context
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.URLUtil
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.io.ByteArrayInputStream
import java.util.UUID

private const val MAX_LOADED_WEBVIEWS = 3
private val BgFrame = Color(0xFF111015)
private val BgToolbar = Color(0xFF1C1B23)
private val BgTabActive = Color(0xFF282633)
private val BgInput = Color(0xFF121117)
private val TextPrimary = Color(0xFFF6F6FA)
private val TextMuted = Color(0xFF9B9AA6)
private val Accent = Color(0xFFFF7139)
private val Violet = Color(0xFFC084FC)
private val BorderSubtle = Color(0x19FFFFFF)

class BrowserTab(
    val id: String = UUID.randomUUID().toString(),
    initialUrl: String,
    val isPrivate: Boolean = false,
    val isGoon: Boolean = false,
) {
    var url by mutableStateOf(initialUrl)
    var title by mutableStateOf(if (isGoon) "Goon Corner" else if (isPrivate) "Private Tab" else "New Tab")
    var isLoading by mutableStateOf(true)
    var progress by mutableFloatStateOf(0.15f)
    var canGoBack by mutableStateOf(false)
    var canGoForward by mutableStateOf(false)
    var blockedCount by mutableIntStateOf(0)
    var desktopMode by mutableStateOf(true)
    var forceDark by mutableStateOf(false)
    var isSleeping by mutableStateOf(false)
    var lastActiveAt by mutableStateOf(System.currentTimeMillis())
    var webView: WebView? = null
}

class MainActivity : ComponentActivity() {
    private val tabs = mutableStateListOf<BrowserTab>()
    private var activeTabId by mutableStateOf("")
    private var adBlockEnabled by mutableStateOf(true)
    private var fullscreenView by mutableStateOf<View?>(null)
    private var fullscreenCallback: WebChromeClient.CustomViewCallback? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, true)
        window.statusBarColor = 0xFF111015.toInt()
        window.navigationBarColor = 0xFF111015.toInt()

        if (tabs.isEmpty()) {
            openTab("https://duckduckgo.com", makeActive = true)
        }

        setContent {
            RustplorerTabletUI()
        }
    }

    override fun onPause() {
        super.onPause()
        tabs.firstOrNull { it.id == activeTabId }?.webView?.onPause()
    }

    override fun onResume() {
        super.onResume()
        tabs.firstOrNull { it.id == activeTabId }?.webView?.onResume()
    }

    override fun onDestroy() {
        tabs.forEach { tab ->
            tab.webView?.destroy()
            tab.webView = null
        }
        super.onDestroy()
    }

    private fun openTab(
        url: String = "https://duckduckgo.com",
        isPrivate: Boolean = false,
        isGoon: Boolean = false,
        makeActive: Boolean = true,
    ) {
        val tab = BrowserTab(
            initialUrl = url,
            isPrivate = isPrivate || isGoon,
            isGoon = isGoon,
        )
        tabs.add(tab)
        if (makeActive) {
            selectTab(tab.id)
        }
    }

    private fun selectTab(tabId: String) {
        tabs.firstOrNull { it.id == activeTabId }?.webView?.onPause()
        activeTabId = tabId
        val target = tabs.firstOrNull { it.id == tabId } ?: return
        target.lastActiveAt = System.currentTimeMillis()
        target.isSleeping = false
        target.webView?.onResume()
        enforceMemoryBudget()
    }

    private fun closeTab(tabId: String) {
        val idx = tabs.indexOfFirst { it.id == tabId }
        if (idx < 0) return
        val tab = tabs.removeAt(idx)
        tab.webView?.stopLoading()
        tab.webView?.destroy()
        tab.webView = null

        if (tabs.isEmpty()) {
            openTab("https://duckduckgo.com", makeActive = true)
        } else if (activeTabId == tabId) {
            val nextIdx = (idx - 1).coerceAtLeast(0).coerceAtMost(tabs.lastIndex)
            selectTab(tabs[nextIdx].id)
        }
    }

    private fun enforceMemoryBudget() {
        val loaded = tabs.filter { it.webView != null && it.id != activeTabId }
        if (loaded.size + 1 <= MAX_LOADED_WEBVIEWS) return
        val toSleep = loaded.sortedBy { it.lastActiveAt }.take(loaded.size + 1 - MAX_LOADED_WEBVIEWS)
        for (t in toSleep) {
            t.webView?.stopLoading()
            t.webView?.destroy()
            t.webView = null
            t.isSleeping = true
            t.isLoading = false
        }
    }

    private fun shredGoonAndPrivate() {
        val toRemove = tabs.filter { it.isGoon || it.isPrivate }.map { it.id }
        toRemove.forEach { closeTab(it) }
        CookieManager.getInstance().removeAllCookies(null)
        CookieManager.getInstance().flush()
        WebStorage.getInstance().deleteAllData()
        Toast.makeText(this, "Private & Goon sessions shredded", Toast.LENGTH_SHORT).show()
    }

    private fun enterFullscreen(view: View, callback: WebChromeClient.CustomViewCallback) {
        fullscreenView = view
        fullscreenCallback = callback
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller.hide(WindowInsetsCompat.Type.systemBars())
    }

    private fun exitFullscreen() {
        fullscreenCallback?.onCustomViewHidden()
        fullscreenCallback = null
        fullscreenView = null
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.show(WindowInsetsCompat.Type.systemBars())
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun createTabWebView(tab: BrowserTab): WebView {
        val wv = WebView(this)
        wv.layoutParams = ViewGroup.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.MATCH_PARENT
        )
        wv.setBackgroundColor(0xFF111015.toInt())

        val s = wv.settings
        s.javaScriptEnabled = true
        s.domStorageEnabled = !tab.isPrivate
        s.databaseEnabled = !tab.isPrivate
        s.mediaPlaybackRequiresUserGesture = false
        s.allowFileAccess = false
        s.useWideViewPort = true
        s.loadWithOverviewMode = true
        s.builtInZoomControls = true
        s.displayZoomControls = false
        s.mixedContentMode = WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE
        applyUserAgent(wv, tab.desktopMode)
        applyForceDark(wv, tab.forceDark)

        if (tab.isPrivate) {
            s.cacheMode = WebSettings.LOAD_NO_CACHE
        }

        wv.setDownloadListener { dlUrl, userAgent, contentDisposition, mimetype, _ ->
            runCatching {
                val request = DownloadManager.Request(Uri.parse(dlUrl))
                val fileName = URLUtil.guessFileName(dlUrl, contentDisposition, mimetype)
                request.setMimeType(mimetype)
                request.addRequestHeader("User-Agent", userAgent)
                request.setTitle(fileName)
                request.setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                request.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, fileName)
                val dm = getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager
                dm.enqueue(request)
                Toast.makeText(this, "Downloading $fileName…", Toast.LENGTH_SHORT).show()
            }
        }

        wv.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                val target = request?.url?.toString() ?: return false
                val low = target.lowercase()
                if (low.startsWith("http://") || low.startsWith("https://")) {
                    val cleaned = AdBlockEngine.stripTrackingParams(target)
                    if (cleaned != target) {
                        view?.loadUrl(cleaned)
                        return true
                    }
                    return false
                }
                return true
            }

            override fun shouldInterceptRequest(view: WebView?, request: WebResourceRequest?): WebResourceResponse? {
                if (!adBlockEnabled) return null
                val reqUrl = request?.url?.toString() ?: return null
                val pageHost = runCatching { Uri.parse(tab.url).host?.lowercase() }.getOrNull() ?: ""
                if (AdBlockEngine.shouldBlock(reqUrl, pageHost)) {
                    tab.blockedCount += 1
                    return WebResourceResponse("text/plain", "utf-8", ByteArrayInputStream(ByteArray(0)))
                }
                return null
            }

            override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
                tab.isLoading = true
                if (!url.isNullOrBlank()) tab.url = url
                tab.canGoBack = view?.canGoBack() == true
                tab.canGoForward = view?.canGoForward() == true
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                tab.isLoading = false
                if (!url.isNullOrBlank()) tab.url = url
                val t = view?.title
                if (!t.isNullOrBlank()) tab.title = t
                tab.canGoBack = view?.canGoBack() == true
                tab.canGoForward = view?.canGoForward() == true
                if (tab.forceDark) injectForceDarkFallbackCss(view)
            }
        }

        wv.webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(view: WebView?, newProgress: Int) {
                tab.progress = (newProgress / 100f).coerceIn(0f, 1f)
                if (newProgress >= 100) tab.isLoading = false
            }

            override fun onReceivedTitle(view: WebView?, title: String?) {
                if (!title.isNullOrBlank()) tab.title = title
            }

            override fun onShowCustomView(view: View?, callback: CustomViewCallback?) {
                if (view != null && callback != null) {
                    enterFullscreen(view, callback)
                }
            }

            override fun onHideCustomView() {
                exitFullscreen()
            }
        }

        wv.loadUrl(tab.url)
        tab.webView = wv
        return wv
    }

    private fun applyUserAgent(wv: WebView?, desktop: Boolean) {
        val settings = wv?.settings ?: return
        settings.userAgentString = if (desktop) {
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        } else {
            null
        }
    }

    @Suppress("DEPRECATION")
    private fun applyForceDark(wv: WebView?, enabled: Boolean) {
        val settings = wv?.settings ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            settings.isAlgorithmicDarkeningAllowed = enabled
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            settings.forceDark = if (enabled) WebSettings.FORCE_DARK_ON else WebSettings.FORCE_DARK_OFF
        }
        if (enabled) {
            injectForceDarkFallbackCss(wv)
        } else {
            wv?.evaluateJavascript("document.getElementById('rp-dark')?.remove();", null)
        }
    }

    private fun injectForceDarkFallbackCss(wv: WebView?) {
        val js = """
            (() => {
              if (document.getElementById('rp-dark')) return;
              const s = document.createElement('style');
              s.id = 'rp-dark';
              s.textContent = 'html{filter:invert(0.92) hue-rotate(180deg)!important;background:#111!important}img,video,picture,canvas{filter:invert(1) hue-rotate(180deg)!important}';
              (document.head||document.documentElement).appendChild(s);
            })();
        """.trimIndent()
        wv?.evaluateJavascript(js, null)
    }

    @Composable
    private fun RustplorerTabletUI() {
        val activeTab = tabs.firstOrNull { it.id == activeTabId } ?: tabs.first()
        var omniboxText by remember(activeTab.id, activeTab.url) { mutableStateOf(activeTab.url) }
        val focusManager = LocalFocusManager.current

        BackHandler {
            when {
                fullscreenView != null -> exitFullscreen()
                activeTab.canGoBack -> activeTab.webView?.goBack()
                tabs.size > 1 -> closeTab(activeTab.id)
                else -> finish()
            }
        }

        Box(modifier = Modifier.fillMaxSize().background(BgFrame)) {
            Column(modifier = Modifier.fillMaxSize().statusBarsPadding()) {
                // 1. Tablet Horizontal Tab Strip
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(44.dp)
                        .background(BgFrame)
                        .padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    // Goon Corner Quick Button
                    ToolbarChip(
                        label = "🌙 Goon",
                        active = activeTab.isGoon,
                        accent = Violet,
                        onClick = {
                            val existing = tabs.firstOrNull { it.isGoon }
                            if (existing != null) selectTab(existing.id)
                            else openTab("https://duckduckgo.com", isPrivate = true, isGoon = true, makeActive = true)
                        }
                    )
                    Spacer(Modifier.width(6.dp))

                    // Scrollable Tab Pills
                    Row(
                        modifier = Modifier
                            .weight(1f)
                            .horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        tabs.forEach { t ->
                            val isActive = t.id == activeTab.id
                            Row(
                                modifier = Modifier
                                    .height(34.dp)
                                    .widthIn(min = 110.dp, max = 210.dp)
                                    .clip(RoundedCornerShape(9.dp))
                                    .background(if (isActive) BgTabActive else Color.Transparent)
                                    .border(
                                        width = 1.dp,
                                        color = if (isActive) BorderSubtle else Color.Transparent,
                                        shape = RoundedCornerShape(9.dp)
                                    )
                                    .clickable { selectTab(t.id) }
                                    .padding(horizontal = 10.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(7.dp)
                                        .clip(CircleShape)
                                        .background(
                                            when {
                                                t.isGoon -> Violet
                                                t.isPrivate -> Color(0xFFA855F7)
                                                t.isSleeping -> TextMuted
                                                else -> Accent
                                            }
                                        )
                                )
                                Spacer(Modifier.width(7.dp))
                                Text(
                                    text = (if (t.isSleeping) "🌙 " else "") + t.title,
                                    color = if (isActive) TextPrimary else TextMuted,
                                    fontSize = 12.5.sp,
                                    fontWeight = if (isActive) FontWeight.SemiBold else FontWeight.Normal,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f)
                                )
                                Spacer(Modifier.width(6.dp))
                                Text(
                                    text = "✕",
                                    color = TextMuted,
                                    fontSize = 12.sp,
                                    modifier = Modifier
                                        .clip(CircleShape)
                                        .clickable { closeTab(t.id) }
                                        .padding(horizontal = 4.dp, vertical = 2.dp)
                                )
                            }
                        }
                        // '+' New Tab button right next to tabs
                        ToolbarIconBtn(label = "+", onClick = { openTab() })
                    }

                    Spacer(Modifier.width(4.dp))
                    ToolbarChip(
                        label = "+ Private",
                        active = activeTab.isPrivate && !activeTab.isGoon,
                        accent = Violet,
                        onClick = { openTab("https://duckduckgo.com", isPrivate = true, makeActive = true) }
                    )
                    if (tabs.any { it.isGoon || it.isPrivate }) {
                        Spacer(Modifier.width(4.dp))
                        ToolbarChip(
                            label = "Shred",
                            active = false,
                            accent = Color(0xFFEF4444),
                            onClick = { shredGoonAndPrivate() }
                        )
                    }
                }

                // 2. Smart Omnibox & Controls Toolbar
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(48.dp)
                        .background(BgToolbar)
                        .padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    ToolbarIconBtn("←", enabled = activeTab.canGoBack) { activeTab.webView?.goBack() }
                    ToolbarIconBtn("→", enabled = activeTab.canGoForward) { activeTab.webView?.goForward() }
                    ToolbarIconBtn(if (activeTab.isLoading) "✕" else "↻") {
                        if (activeTab.isLoading) activeTab.webView?.stopLoading()
                        else activeTab.webView?.reload()
                    }
                    ToolbarIconBtn("⌂") { activeTab.webView?.loadUrl("https://duckduckgo.com") }

                    // Omnibox
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .height(34.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(BgInput)
                            .border(1.dp, BorderSubtle, RoundedCornerShape(10.dp))
                            .padding(horizontal = 12.dp),
                        contentAlignment = Alignment.CenterStart
                    ) {
                        BasicTextField(
                            value = omniboxText,
                            onValueChange = { omniboxText = it },
                            singleLine = true,
                            textStyle = TextStyle(color = TextPrimary, fontSize = 13.5.sp),
                            cursorBrush = SolidColor(Accent),
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
                            keyboardActions = KeyboardActions(onGo = {
                                val resolved = AdBlockEngine.resolveInput(omniboxText)
                                activeTab.url = resolved
                                activeTab.webView?.loadUrl(resolved)
                                focusManager.clearFocus()
                            }),
                            modifier = Modifier.fillMaxWidth()
                        )
                    }

                    ToolbarChip(
                        label = if (activeTab.desktopMode) "PC" else "Mob",
                        active = activeTab.desktopMode,
                        accent = Accent,
                        onClick = {
                            activeTab.desktopMode = !activeTab.desktopMode
                            applyUserAgent(activeTab.webView, activeTab.desktopMode)
                            activeTab.webView?.reload()
                        }
                    )
                    ToolbarChip(
                        label = "Dark",
                        active = activeTab.forceDark,
                        accent = Accent,
                        onClick = {
                            activeTab.forceDark = !activeTab.forceDark
                            applyForceDark(activeTab.webView, activeTab.forceDark)
                        }
                    )
                    ToolbarChip(
                        label = if (adBlockEnabled) "🛡 ${activeTab.blockedCount}" else "🛡 Off",
                        active = adBlockEnabled,
                        accent = Color(0xFF34D399),
                        onClick = {
                            adBlockEnabled = !adBlockEnabled
                            activeTab.webView?.reload()
                        }
                    )
                }

                // 3. Loading Progress Bar
                if (activeTab.isLoading) {
                    LinearProgressIndicator(
                        progress = { activeTab.progress },
                        modifier = Modifier.fillMaxWidth().height(2.5.dp),
                        color = Accent,
                        trackColor = BgToolbar,
                    )
                }

                // 4. WebView Viewport (keyed by tab.id so each tab preserves its WebView cleanly)
                Box(modifier = Modifier.weight(1f).fillMaxWidth().background(Color.Black)) {
                    tabs.filter { it.id == activeTab.id }.forEach { current ->
                        key(current.id) {
                            AndroidView(
                                factory = {
                                    current.webView ?: createTabWebView(current)
                                },
                                modifier = Modifier.fillMaxSize()
                            )
                        }
                    }
                }
            }

            // 5. Native Edge-to-Edge Video Fullscreen Overlay
            val custom = fullscreenView
            if (custom != null) {
                Box(modifier = Modifier.fillMaxSize().background(Color.Black)) {
                    AndroidView(
                        factory = {
                            (custom.parent as? ViewGroup)?.removeView(custom)
                            FrameLayout(it).apply {
                                addView(
                                    custom,
                                    FrameLayout.LayoutParams(
                                        ViewGroup.LayoutParams.MATCH_PARENT,
                                        ViewGroup.LayoutParams.MATCH_PARENT
                                    )
                                )
                            }
                        },
                        modifier = Modifier.fillMaxSize()
                    )
                }
            }
        }
    }

    @Composable
    private fun ToolbarIconBtn(label: String, enabled: Boolean = true, onClick: () -> Unit) {
        Box(
            modifier = Modifier
                .size(34.dp)
                .clip(RoundedCornerShape(8.dp))
                .clickable(enabled = enabled, onClick = onClick),
            contentAlignment = Alignment.Center
        ) {
            Text(
                text = label,
                color = if (enabled) TextPrimary else Color(0x44FFFFFF),
                fontSize = 16.sp,
                fontWeight = FontWeight.Medium
            )
        }
    }

    @Composable
    private fun ToolbarChip(label: String, active: Boolean, accent: Color, onClick: () -> Unit) {
        Box(
            modifier = Modifier
                .height(30.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(if (active) accent.copy(alpha = 0.22f) else Color(0x0FFFFFFF))
                .border(
                    width = 1.dp,
                    color = if (active) accent.copy(alpha = 0.55f) else BorderSubtle,
                    shape = RoundedCornerShape(8.dp)
                )
                .clickable(onClick = onClick)
                .padding(horizontal = 9.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                text = label,
                color = if (active) Color.White else TextMuted,
                fontSize = 11.5.sp,
                fontWeight = FontWeight.SemiBold
            )
        }
    }
}
