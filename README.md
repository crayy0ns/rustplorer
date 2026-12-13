<p align="center">
  <img src="assets/rustplorer.png" width="96" alt="Rustplorer Logo" />
</p>

# Rustplorer

A fast, privacy-focused, Firefox-inspired desktop web browser built in Rust using **`tao`** + **`wry`** (multi-webview architecture: WebView2 on Windows, WebKitGTK on Linux), **`rusqlite`** (bundled SQLite), and **`tokio`**.

---

## Architecture Overview

Rustplorer uses a dual-layer multi-webview architecture:
1. **Chrome Layer (`rustplorer://chrome/`)**: A full-window HTML/CSS/JS browser chrome WebView rendering the Firefox Proton-inspired UI (horizontal floating pill tabs & toggleable vertical sidebar tabs, Smart Omnibox, Bookmarks toolbar, Find-in-Page bar, Privacy Shield, and modals).
2. **Content Layer (`TabManager` + `ContextPool`)**: Per-tab child WebViews (`build_as_child` on Windows/macOS; `build_gtk` on Linux) partitioned by `WebContext`:
   - Default profile directory (`profiles/default`)
   - Isolated **Tab Group / Container** partitions (`profiles/containers/<group_id>`)
   - Ephemeral **`TempDir`-backed Private Browsing** contexts (`Ctrl+Shift+P`) with `with_incognito(true)` that discard all cookies, cache, and history on close.
3. **Non-Blocking Persistence (`StorageService`)**: Runs bundled SQLite (`rusqlite`, WAL mode) on a dedicated background worker thread (`src/storage/mod.rs`), keeping the UI event loop responsive during heavy page loads.

### Directory Structure

```text
src/
├── main.rs                  # Binary entry point & tracing setup
├── lib.rs                   # Library root exposing modules for tests
├── error.rs                 # Structured BrowserError (thiserror)
├── config/
│   ├── mod.rs               # AppConfig synced atomically with config.toml
│   └── paths.rs             # OS-standard config/data/profile/CSS paths
├── storage/
│   ├── mod.rs               # Non-blocking background SQLite StorageService
│   ├── db.rs                # Schema migrations & WAL configuration
│   ├── bookmarks.rs         # Bookmarks CRUD + Netscape HTML import/export
│   ├── history.rs           # Chronological history & granular deletion
│   ├── downloads.rs         # Download history & progress tracking
│   ├── permissions.rs       # Per-site zoom, force dark, Shield whitelist, HTTPS exceptions
│   ├── notes.rs             # Quick Notes side-panel persistence
│   ├── goon.rs              # Isolated Goon Corner stash vault
│   └── session.rs           # Session restore & crash-recovery flag
├── core/
│   ├── memory.rs            # Cross-platform process-tree RAM telemetry & OS working-set trimmer
│   ├── omnibox.rs           # URL/localhost/IP/about:/@shortcut parsing & fuzzy autocomplete
│   ├── adblock.rs           # EasyList-style ruleset + ClearURLs tracking parameter stripper
│   ├── tabs.rs              # TabManager, pinning, groups, undo stack, hibernation, LRU caps
│   ├── reader.rs            # Reader Mode article store & HTML sanitizer
│   ├── shortcuts.rs         # Remappable Firefox-standard & next-gen keyboard shortcuts
│   └── screenshot.rs        # Viewport/region PNG capture + clipboard integration
├── ipc/
│   ├── mod.rs               # Typed ChromeCommand & HostEvent JSON protocol with origin gating
│   └── internal_pages.rs    # Handlers for about:* internal pages
├── browser/
│   ├── mod.rs               # BrowserApp, event loop, session restore, hibernation & RAM ticker
│   ├── events.rs            # EventLoopProxy AppEvent definitions
│   ├── window.rs            # Frameless BrowserWindow, Split View, Workspaces, Compact & Notes UI
│   ├── webview_host.rs      # Cross-platform WebView2 / WebKitGTK builder & memory/policy hooks
│   ├── protocol.rs          # Custom rustplorer:// & about:* protocol server (nosniff headers)
│   └── download_manager.rs  # WebView + reqwest streaming downloads, cancel/retry/open
└── ui/
    ├── chrome.{html,css,js} # Frameless Proton/Zen chrome, Command Palette, Split Divider & Notes
    ├── inject_page.js       # Ad/tracker blocker, Force Dark, PiP, hover URL pill, Alt+Click split
    ├── about_pages.css      # Shared internal pages styling
    └── {newtab,settings,history,bookmarks,downloads,reader,https_warning,goon}.html
```

---

## Build Instructions & OS Dependencies

### Prerequisites
- Rust stable toolchain (`1.80+`, tested with `1.100.1`).

### Windows (WebView2)
1. **Runtime**: Microsoft Edge **WebView2 Runtime** (pre-installed on Windows 10/11; otherwise install from Microsoft WebView2 Evergreen Bootstrapper).
2. **Compiler Toolchain**:
   - Either **Visual Studio 2022** with *Desktop development with C++* + Windows 10/11 SDK (`x86_64-pc-windows-msvc`),
   - Or **WinLibs / MinGW-w64** (`x86_64-pc-windows-gnu`) with `gcc` on `PATH`.
3. Build & run:
   ```powershell
   cargo test
   cargo build --release
   cargo run --release
   ```

### Linux (WebKitGTK & GTK3)
Install system development libraries before building:

- **Ubuntu / Debian**:
  ```bash
  sudo apt update
  sudo apt install -y build-essential pkg-config libssl-dev \
    libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev \
    libayatana-appindicator3-dev libxdo-dev libxcb-shape0-dev libxcb-xfixes0-dev
  ```
- **Fedora**:
  ```bash
  sudo dnf install -y gcc pkg-config openssl-devel \
    gtk3-devel webkit2gtk4.1-devel libsoup3-devel libappindicator-gtk3-devel
  ```
- **Arch Linux**:
  ```bash
  sudo pacman -S --needed base-devel pkgconf openssl gtk3 webkit2gtk-4.1 libsoup3 libayatana-appindicator
  ```

Then build & run:
```bash
cargo test
cargo build --release
cargo run --release
```

---

## Configuration & Customization

Rustplorer stores configuration and user stylesheets in the OS configuration directory:
- **Windows**: `%APPDATA%\rustplorer\Rustplorer\config\`
- **Linux**: `~/.config/rustplorer/`

Files:
- `config.toml`: Human-readable settings synced with `about:settings` (search engines, `@` keyword shortcuts, theme, accent color, tab layout, sleep timeout, privacy toggles, and remappable keyboard shortcuts).
- `chrome/userChrome.css`: Optional custom CSS injected into the browser chrome UI.
- `chrome/userContent.css`: Optional custom CSS injected into all web pages.
- `filters/*.txt`: Drop additional EasyList-format `.txt` filter lists here to extend the built-in tracker blocker.

---

## Next-Gen Productivity, Privacy & Ultra-Low-RAM Features

- **Frameless Chrome & Dual Layouts:** Windows 11 integrated caption controls, horizontal tab strip, and toggleable vertical tree sidebar (`Ctrl+Shift+E`), plus **Zen Compact Mode** (`Ctrl+Shift+C`) hiding toolbars until top-edge hover.
- **True Dual-WebView Split View (`Ctrl+Alt+S` / `Alt+Click` any link):** Side-by-side browsing with a draggable split divider and pane swap.
- **Workspaces / Spaces:** Filter and isolate open tabs by workspace container (*Work*, *Personal*, *Dev*, *Goon*).
- **Universal Command Palette (`Ctrl+K`):** Fuzzy-search actions, open tabs, and workspaces from one keyboard-first palette.
- **Per-Site Force Dark (`Alt+Shift+D`), Picture-in-Picture (`Alt+P`) & SQLite Quick Notes (`Alt+N`):** Persisted dark overrides, floating video PiP, and a 320px Markdown/URL-clipping side drawer.
- **Ultra-Low-RAM Engine:** `0 MB` lazy background tabs, configurable `1`-tab Extreme / `2`-tab Ultra-Low LRU WebView caps, native OS working-set trimming on minimize & 20s ticks, V8 heap limits, and 1-worker Tokio runtime.
- **IPC Privilege Separation & ClearURLs:** External web pages cannot invoke privileged host IPC commands (`SaveConfig`, `ListHistory`, `OpenDownloadFile`, etc.) or `file://`/`javascript:` tab opens; `utm_*`, `fbclid`, `gclid`, and tracking query parameters are stripped automatically.

---

## Default Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+T` | New Tab |
| `Ctrl+W` | Close Tab |
| `Ctrl+Shift+T` | Reopen Closed Tab (multi-level undo) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous Tab |
| `Ctrl+1`..`Ctrl+8` / `Ctrl+9` | Switch to Tab 1–8 / Last Tab |
| `Ctrl+M` | Mute / Unmute Active Tab |
| `Ctrl+Shift+U` | Copy Clean URL (Strips Tracking Params) |
| `Ctrl+Shift+A` | Quick Tab Search |
| `Ctrl+Shift+E` | Toggle Horizontal / Vertical Tab Sidebar |
| `Ctrl+N` / `Ctrl+Shift+P` | New Window / New Private Browsing Window |
| `Ctrl+L` | Focus Omnibox |
| `Ctrl+R` / `Ctrl+Shift+R` | Reload / Hard Reload |
| `Alt+Left` / `Alt+Right` | Back / Forward |
| `Alt+Home` | Home |
| `Ctrl+F` | Find in Page |
| `Ctrl+D` | Bookmark Current Page |
| `Ctrl+Shift+B` | Toggle Bookmarks Toolbar |
| `Ctrl+Shift+O` | Open Bookmarks Manager (`about:bookmarks`) |
| `Ctrl+H` | Open History (`about:history`) |
| `Ctrl+J` | Open Downloads (`about:downloads`) |
| `Ctrl+Alt+R` | Toggle Reader Mode |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Per-Site Zoom In / Out / Reset |
| `Ctrl+Shift+S` | Screenshot Viewport (PNG + Clipboard) |
| `Ctrl+K` | Open Universal Command Palette |
| `Ctrl+Alt+S` | Toggle Split View (`Alt+Click` link for Split Peek) |
| `Ctrl+Shift+C` | Toggle Zen Compact Mode |
| `Alt+Shift+D` | Toggle Per-Site Force Dark Mode |
| `Alt+P` | Toggle Picture-in-Picture Video |
| `Alt+N` | Toggle Quick Notes Side Panel |
| `Ctrl+Shift+M` | Free Background RAM Now |
| `Ctrl+Shift+G` | Open Isolated Goon Corner (`about:goon`) |
| `F9` | Boss-Key Panic Decoy Screen |
| `F12` / `Ctrl+Shift+I` | Toggle Developer Tools |
| `Ctrl+,` | Open Settings (`about:settings`) |
