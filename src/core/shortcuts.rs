use std::collections::HashMap;
use tao::keyboard::{KeyCode, ModifiersState};

/// Semantic actions triggered by keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NextTab,
    PrevTab,
    QuickTabSearch,
    NewWindow,
    NewPrivateWindow,
    FocusOmnibox,
    Reload,
    HardReload,
    Back,
    Forward,
    Home,
    FindInPage,
    BookmarkPage,
    ToggleBookmarksBar,
    OpenHistory,
    OpenDownloads,
    OpenBookmarks,
    ReaderMode,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    DevTools,
    ToggleSidebarTabs,
    Screenshot,
    OpenSettings,
    FreeRamNow,
    OpenGoonCorner,
    PanicBossKey,
    CommandPalette,
    ToggleSplitView,
    ToggleCompactMode,
    ToggleForceDark,
    TogglePip,
    ToggleNotesPanel,
    CopyCleanUrl,
    ToggleMuteActiveTab,
    SelectTabIndex(usize),
    ToggleFullscreen,
}

impl ShortcutAction {
    pub fn from_config_key(key: &str) -> Option<Self> {
        match key {
            "new_tab" => Some(Self::NewTab),
            "close_tab" => Some(Self::CloseTab),
            "reopen_closed_tab" => Some(Self::ReopenClosedTab),
            "next_tab" => Some(Self::NextTab),
            "prev_tab" => Some(Self::PrevTab),
            "quick_tab_search" => Some(Self::QuickTabSearch),
            "new_window" => Some(Self::NewWindow),
            "new_private_window" => Some(Self::NewPrivateWindow),
            "focus_omnibox" => Some(Self::FocusOmnibox),
            "reload" => Some(Self::Reload),
            "hard_reload" => Some(Self::HardReload),
            "back" => Some(Self::Back),
            "forward" => Some(Self::Forward),
            "home" => Some(Self::Home),
            "find_in_page" => Some(Self::FindInPage),
            "bookmark_page" => Some(Self::BookmarkPage),
            "toggle_bookmarks_bar" => Some(Self::ToggleBookmarksBar),
            "open_history" => Some(Self::OpenHistory),
            "open_downloads" => Some(Self::OpenDownloads),
            "open_bookmarks" => Some(Self::OpenBookmarks),
            "reader_mode" => Some(Self::ReaderMode),
            "zoom_in" => Some(Self::ZoomIn),
            "zoom_out" => Some(Self::ZoomOut),
            "zoom_reset" => Some(Self::ZoomReset),
            "devtools" | "devtools_alt" => Some(Self::DevTools),
            "toggle_sidebar_tabs" => Some(Self::ToggleSidebarTabs),
            "screenshot" => Some(Self::Screenshot),
            "open_settings" => Some(Self::OpenSettings),
            "free_ram_now" => Some(Self::FreeRamNow),
            "open_goon_corner" => Some(Self::OpenGoonCorner),
            "panic_boss_key" => Some(Self::PanicBossKey),
            "command_palette" => Some(Self::CommandPalette),
            "toggle_split_view" => Some(Self::ToggleSplitView),
            "toggle_compact_mode" => Some(Self::ToggleCompactMode),
            "toggle_force_dark" => Some(Self::ToggleForceDark),
            "toggle_pip" => Some(Self::TogglePip),
            "toggle_notes_panel" => Some(Self::ToggleNotesPanel),
            "copy_clean_url" => Some(Self::CopyCleanUrl),
            "toggle_mute_tab" => Some(Self::ToggleMuteActiveTab),
            "select_tab_1" => Some(Self::SelectTabIndex(1)),
            "select_tab_2" => Some(Self::SelectTabIndex(2)),
            "select_tab_3" => Some(Self::SelectTabIndex(3)),
            "select_tab_4" => Some(Self::SelectTabIndex(4)),
            "select_tab_5" => Some(Self::SelectTabIndex(5)),
            "select_tab_6" => Some(Self::SelectTabIndex(6)),
            "select_tab_7" => Some(Self::SelectTabIndex(7)),
            "select_tab_8" => Some(Self::SelectTabIndex(8)),
            "select_tab_9" => Some(Self::SelectTabIndex(9)),
            "toggle_fullscreen" => Some(Self::ToggleFullscreen),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: &'static str,
}

/// Parses a human-readable shortcut string (e.g. `"Ctrl+Shift+T"`, `"F12"`, `"Ctrl++"`)
/// into normalized modifiers + canonical key name.
pub fn parse_shortcut_str(spec: &str) -> Option<(bool, bool, bool, String)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut key_name: Option<String> = None;

    // Special case for trailing `+` such as `Ctrl++`
    if let Some(prefix) = trimmed.strip_suffix("++") {
        for part in prefix.split('+') {
            match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "super" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                "" => {}
                _ => return None,
            }
        }
        return Some((ctrl, shift, alt, "+".to_string()));
    }

    for part in trimmed.split('+') {
        let p = part.trim();
        match p.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "super" => ctrl = true,
            "shift" => shift = true,
            "alt" | "option" => alt = true,
            other => {
                key_name = Some(normalize_key_token(other));
            }
        }
    }

    key_name.map(|k| (ctrl, shift, alt, k))
}

fn normalize_key_token(tok: &str) -> String {
    match tok.to_ascii_lowercase().as_str() {
        "plus" | "=" | "equal" => "+".to_string(),
        "minus" | "-" => "-".to_string(),
        "comma" | "," => ",".to_string(),
        "tab" => "Tab".to_string(),
        "left" | "arrowleft" => "Left".to_string(),
        "right" | "arrowright" => "Right".to_string(),
        "home" => "Home".to_string(),
        "f5" => "F5".to_string(),
        "f9" => "F9".to_string(),
        "f11" => "F11".to_string(),
        "f12" => "F12".to_string(),
        "esc" | "escape" => "Escape".to_string(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other => other.to_string(),
    }
}

/// Converts a `tao` key event into a normalized `(ctrl, shift, alt, key_token)` tuple.
pub fn normalize_tao_key(modifiers: ModifiersState, code: KeyCode) -> Option<(bool, bool, bool, String)> {
    let ctrl = modifiers.control_key() || modifiers.super_key();
    let shift = modifiers.shift_key();
    let alt = modifiers.alt_key();

    let key = match code {
        KeyCode::KeyA => "A",
        KeyCode::KeyB => "B",
        KeyCode::KeyC => "C",
        KeyCode::KeyD => "D",
        KeyCode::KeyE => "E",
        KeyCode::KeyF => "F",
        KeyCode::KeyG => "G",
        KeyCode::KeyH => "H",
        KeyCode::KeyI => "I",
        KeyCode::KeyJ => "J",
        KeyCode::KeyK => "K",
        KeyCode::KeyL => "L",
        KeyCode::KeyM => "M",
        KeyCode::KeyN => "N",
        KeyCode::KeyO => "O",
        KeyCode::KeyP => "P",
        KeyCode::KeyQ => "Q",
        KeyCode::KeyR => "R",
        KeyCode::KeyS => "S",
        KeyCode::KeyT => "T",
        KeyCode::KeyU => "U",
        KeyCode::KeyV => "V",
        KeyCode::KeyW => "W",
        KeyCode::KeyX => "X",
        KeyCode::KeyY => "Y",
        KeyCode::KeyZ => "Z",
        KeyCode::Digit0 | KeyCode::Numpad0 => "0",
        KeyCode::Digit1 | KeyCode::Numpad1 => "1",
        KeyCode::Digit2 | KeyCode::Numpad2 => "2",
        KeyCode::Digit3 | KeyCode::Numpad3 => "3",
        KeyCode::Digit4 | KeyCode::Numpad4 => "4",
        KeyCode::Digit5 | KeyCode::Numpad5 => "5",
        KeyCode::Digit6 | KeyCode::Numpad6 => "6",
        KeyCode::Digit7 | KeyCode::Numpad7 => "7",
        KeyCode::Digit8 | KeyCode::Numpad8 => "8",
        KeyCode::Digit9 | KeyCode::Numpad9 => "9",
        KeyCode::Equal | KeyCode::NumpadAdd => "+",
        KeyCode::Minus | KeyCode::NumpadSubtract => "-",
        KeyCode::Comma => ",",
        KeyCode::Tab => "Tab",
        KeyCode::ArrowLeft => "Left",
        KeyCode::ArrowRight => "Right",
        KeyCode::Home => "Home",
        KeyCode::F5 => "F5",
        KeyCode::F9 => "F9",
        KeyCode::F11 => "F11",
        KeyCode::F12 => "F12",
        KeyCode::Escape => "Escape",
        _ => return None,
    };

    Some((ctrl, shift, alt, key.to_string()))
}

/// Compiled shortcut lookup table built from `AppConfig.shortcuts`.
#[derive(Debug, Clone)]
pub struct ShortcutMap {
    bindings: HashMap<(bool, bool, bool, String), ShortcutAction>,
}

impl ShortcutMap {
    pub fn from_config(shortcuts: &HashMap<String, String>) -> Self {
        let mut bindings = HashMap::new();
        for (name, spec) in shortcuts {
            if let Some(action) = ShortcutAction::from_config_key(name) {
                if let Some(parsed) = parse_shortcut_str(spec) {
                    bindings.insert(parsed, action);
                }
            }
        }
        Self { bindings }
    }

    pub fn match_tao(&self, modifiers: ModifiersState, code: KeyCode) -> Option<ShortcutAction> {
        let combo = normalize_tao_key(modifiers, code)?;
        self.bindings.get(&combo).copied()
    }

    pub fn match_js(&self, ctrl: bool, shift: bool, alt: bool, key: &str) -> Option<ShortcutAction> {
        let normalized = normalize_key_token(&key.to_ascii_lowercase());
        self.bindings
            .get(&(ctrl, shift, alt, normalized))
            .copied()
    }

    pub fn match_vk(&self, ctrl: bool, shift: bool, alt: bool, vk: u32) -> Option<ShortcutAction> {
        let key = normalize_vk_key(vk)?;
        self.bindings
            .get(&(ctrl, shift, alt, key.to_string()))
            .copied()
    }
}

/// Maps a Windows Virtual-Key code (`VK_*`) to the canonical shortcut token.
pub fn normalize_vk_key(vk: u32) -> Option<&'static str> {
    let tok = match vk {
        0x41 => "A",
        0x42 => "B",
        0x43 => "C",
        0x44 => "D",
        0x45 => "E",
        0x46 => "F",
        0x47 => "G",
        0x48 => "H",
        0x49 => "I",
        0x4A => "J",
        0x4B => "K",
        0x4C => "L",
        0x4D => "M",
        0x4E => "N",
        0x4F => "O",
        0x50 => "P",
        0x51 => "Q",
        0x52 => "R",
        0x53 => "S",
        0x54 => "T",
        0x55 => "U",
        0x56 => "V",
        0x57 => "W",
        0x58 => "X",
        0x59 => "Y",
        0x5A => "Z",
        0x30 | 0x60 => "0",
        0x31 | 0x61 => "1",
        0x32 | 0x62 => "2",
        0x33 | 0x63 => "3",
        0x34 | 0x64 => "4",
        0x35 | 0x65 => "5",
        0x36 | 0x66 => "6",
        0x37 | 0x67 => "7",
        0x38 | 0x68 => "8",
        0x39 | 0x69 => "9",
        0xBB | 0x6B => "+",
        0xBD | 0x6D => "-",
        0xBC => ",",
        0x09 => "Tab",
        0x25 => "Left",
        0x27 => "Right",
        0x24 => "Home",
        0x74 => "F5",
        0x78 => "F9",
        0x7A => "F11",
        0x7B => "F12",
        0x1B => "Escape",
        _ => return None,
    };
    Some(tok)
}
