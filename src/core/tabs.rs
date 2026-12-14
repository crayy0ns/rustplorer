use crate::config::TabGroupConfig;
use crate::storage::session::{SessionGroupRecord, SessionTabRecord};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

pub type TabId = String;
pub type GroupId = String;

/// Allows only `http://`, `https://`, or safe raster `data:image/` favicons within size limits.
pub fn sanitize_favicon(fav: &str) -> String {
    let trimmed = fav.trim();
    if trimmed.is_empty() || trimmed.len() > 8192 || trimmed.chars().any(|c| c.is_control()) {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        if let Ok(parsed) = url::Url::parse(trimmed) {
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            if !host.is_empty() && host != "rustplorer" && !host.starts_with("rustplorer.") {
                return trimmed.to_string();
            }
        }
        return String::new();
    }
    if let Some(after) = lower.strip_prefix("data:image/") {
        if !after.contains(',') {
            return String::new();
        }
        let subtype = after.split([';', ',']).next().unwrap_or("");
        if matches!(
            subtype,
            "png"
                | "jpeg"
                | "jpg"
                | "webp"
                | "gif"
                | "x-icon"
                | "vnd.microsoft.icon"
                | "bmp"
                | "ico"
                | "avif"
        ) {
            return trimmed.to_string();
        }
    }
    String::new()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryNavEntry {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabState {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub is_loading: bool,
    pub is_audio_playing: bool,
    pub is_muted: bool,
    pub is_pinned: bool,
    pub is_sleeping: bool,
    pub group_id: Option<GroupId>,
    #[serde(skip)]
    pub last_active: DateTime<Utc>,
    pub zoom_level: f64,
    pub blocked_count: u64,
    pub is_reader_mode: bool,
    pub is_https: bool,
    pub mixed_content: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    #[serde(skip)]
    pub history_stack: Vec<HistoryNavEntry>,
    #[serde(skip)]
    pub history_index: usize,
    #[serde(skip)]
    pub is_history_nav: bool,
}

impl TabState {
    pub fn new(url: String, group_id: Option<GroupId>) -> Self {
        let is_internal = url.starts_with("about:") || url.starts_with("rustplorer://");
        let is_https = url.starts_with("https://") || is_internal;
        let title = if url == "about:newtab" {
            "New Tab".to_string()
        } else if url.starts_with("about:privacy") {
            "Privacy Check & DNS".to_string()
        } else if url.starts_with("about:goon") {
            "Goon Corner".to_string()
        } else {
            url.clone()
        };
        Self {
            id: Uuid::new_v4().to_string(),
            url: url.clone(),
            title,
            favicon: String::new(),
            is_loading: !is_internal,
            is_audio_playing: false,
            is_muted: false,
            is_pinned: false,
            is_sleeping: false,
            group_id,
            last_active: Utc::now(),
            zoom_level: 1.0,
            blocked_count: 0,
            is_reader_mode: false,
            is_https,
            mixed_content: false,
            can_go_back: false,
            can_go_forward: false,
            history_stack: vec![HistoryNavEntry {
                url,
                title: String::new(),
            }],
            history_index: 0,
            is_history_nav: false,
        }
    }

    pub fn push_navigation(&mut self, url: &str, title: &str) {
        if let Some(current) = self.history_stack.get(self.history_index) {
            if current.url == url {
                return;
            }
        }
        if self.history_index + 1 < self.history_stack.len() {
            self.history_stack.truncate(self.history_index + 1);
        }
        self.history_stack.push(HistoryNavEntry {
            url: url.to_string(),
            title: title.to_string(),
        });
        while self.history_stack.len() > 50 {
            self.history_stack.remove(0);
        }
        self.history_index = self.history_stack.len().saturating_sub(1);
        self.sync_nav_flags();
    }

    /// Updates URL/history for client-side SPA navigations (`pushState`, `popstate`).
    pub fn update_spa_url(&mut self, new_url: &str, title: &str) {
        if new_url.is_empty() || new_url == self.url {
            return;
        }
        self.url = new_url.to_string();
        self.is_https = new_url.starts_with("https://")
            || new_url.starts_with("about:")
            || new_url.starts_with("rustplorer://");
        self.is_reader_mode = new_url.starts_with("about:reader");
        if self.is_history_nav {
            if let Some(entry) = self.history_stack.get_mut(self.history_index) {
                entry.url = new_url.to_string();
                if !title.trim().is_empty() {
                    entry.title = title.trim().to_string();
                }
            }
            self.is_history_nav = false;
        } else {
            self.push_navigation(new_url, title);
        }
    }

    pub fn go_back(&mut self) -> Option<String> {
        if self.history_index > 0 {
            self.history_index -= 1;
            self.sync_nav_flags();
            return self.history_stack.get(self.history_index).map(|e| e.url.clone());
        }
        None
    }

    pub fn go_forward(&mut self) -> Option<String> {
        if self.history_index + 1 < self.history_stack.len() {
            self.history_index += 1;
            self.sync_nav_flags();
            return self.history_stack.get(self.history_index).map(|e| e.url.clone());
        }
        None
    }

    pub fn go_to_history_index(&mut self, index: usize) -> Option<String> {
        if index < self.history_stack.len() {
            self.history_index = index;
            self.sync_nav_flags();
            return self.history_stack.get(index).map(|e| e.url.clone());
        }
        None
    }

    pub fn sync_nav_flags(&mut self) {
        self.can_go_back = self.history_index > 0;
        self.can_go_forward = self.history_index + 1 < self.history_stack.len();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TabGroup {
    pub id: GroupId,
    pub name: String,
    pub color: String,
}

impl From<&TabGroupConfig> for TabGroup {
    fn from(cfg: &TabGroupConfig) -> Self {
        Self {
            id: cfg.id.clone(),
            name: cfg.name.clone(),
            color: cfg.color.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub is_pinned: bool,
    pub group_id: Option<GroupId>,
    pub original_index: usize,
}

/// Manages tabs, pinned ordering, groups/containers, undo stack, and hibernation.
#[derive(Debug, Clone)]
pub struct TabManager {
    pub tabs: Vec<TabState>,
    pub active_tab_id: Option<TabId>,
    pub groups: Vec<TabGroup>,
    pub closed_stack: Vec<ClosedTab>,
}

impl TabManager {
    pub fn new(default_groups: &[TabGroupConfig]) -> Self {
        Self {
            tabs: Vec::new(),
            active_tab_id: None,
            groups: default_groups.iter().map(TabGroup::from).collect(),
            closed_stack: Vec::new(),
        }
    }

    pub fn active_tab(&self) -> Option<&TabState> {
        let id = self.active_tab_id.as_ref()?;
        self.tabs.iter().find(|t| &t.id == id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut TabState> {
        let id = self.active_tab_id.as_ref()?.clone();
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn get_tab(&self, id: &str) -> Option<&TabState> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_tab_mut(&mut self, id: &str) -> Option<&mut TabState> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn open_tab(&mut self, url: String, group_id: Option<GroupId>, make_active: bool) -> TabId {
        let tab = TabState::new(url, group_id);
        let id = tab.id.clone();
        self.tabs.push(tab);
        if make_active || self.active_tab_id.is_none() {
            self.set_active(&id);
        }
        id
    }

    pub fn set_active(&mut self, id: &str) -> bool {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.last_active = Utc::now();
            tab.is_sleeping = false;
            self.active_tab_id = Some(id.to_string());
            true
        } else {
            false
        }
    }

    pub fn close_tab(&mut self, id: &str) -> Option<TabState> {
        let idx = self.tabs.iter().position(|t| t.id == id)?;
        let removed = self.tabs.remove(idx);

        self.closed_stack.push(ClosedTab {
            url: removed.url.clone(),
            title: removed.title.clone(),
            favicon: removed.favicon.clone(),
            is_pinned: removed.is_pinned,
            group_id: removed.group_id.clone(),
            original_index: idx,
        });
        if self.closed_stack.len() > 25 {
            self.closed_stack.remove(0);
        }

        if self.active_tab_id.as_deref() == Some(id) {
            if self.tabs.is_empty() {
                self.active_tab_id = None;
            } else {
                let next_idx = idx.min(self.tabs.len() - 1);
                let next_id = self.tabs[next_idx].id.clone();
                self.set_active(&next_id);
            }
        }

        Some(removed)
    }

    pub fn reopen_closed_tab(&mut self) -> Option<TabId> {
        let closed = self.closed_stack.pop()?;
        let mut tab = TabState::new(closed.url, closed.group_id);
        tab.title = closed.title;
        tab.favicon = closed.favicon;
        tab.is_pinned = closed.is_pinned;
        let id = tab.id.clone();

        let insert_at = closed.original_index.min(self.tabs.len());
        self.tabs.insert(insert_at, tab);
        self.enforce_pinned_prefix();
        self.set_active(&id);
        Some(id)
    }

    pub fn toggle_pin(&mut self, id: &str) -> bool {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.is_pinned = !tab.is_pinned;
            let new_state = tab.is_pinned;
            self.enforce_pinned_prefix();
            return new_state;
        }
        false
    }

    /// Keeps pinned tabs grouped at the start of the tab strip.
    pub fn enforce_pinned_prefix(&mut self) {
        let mut pinned: Vec<TabState> = Vec::new();
        let mut normal: Vec<TabState> = Vec::new();
        for tab in self.tabs.drain(..) {
            if tab.is_pinned {
                pinned.push(tab);
            } else {
                normal.push(tab);
            }
        }
        self.tabs.extend(pinned);
        self.tabs.extend(normal);
    }

    pub fn reorder_tab(&mut self, from_id: &str, to_index: usize) -> bool {
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == from_id) else {
            return false;
        };
        let tab = self.tabs.remove(from_idx);
        let bounded = to_index.min(self.tabs.len());
        self.tabs.insert(bounded, tab);
        self.enforce_pinned_prefix();
        true
    }

    pub fn cycle_tab(&mut self, delta: isize) -> Option<TabId> {
        if self.tabs.is_empty() {
            return None;
        }
        let cur = self
            .active_tab_id
            .as_ref()
            .and_then(|id| self.tabs.iter().position(|t| &t.id == id))
            .unwrap_or(0);
        let len = self.tabs.len() as isize;
        let next = ((cur as isize + delta).rem_euclid(len)) as usize;
        let id = self.tabs[next].id.clone();
        self.set_active(&id);
        Some(id)
    }

    pub fn assign_group(&mut self, tab_id: &str, group_id: Option<GroupId>) {
        if let Some(tab) = self.get_tab_mut(tab_id) {
            tab.group_id = group_id;
        }
    }

    pub fn upsert_group(&mut self, id: String, name: String, color: String) {
        if let Some(existing) = self.groups.iter_mut().find(|g| g.id == id) {
            existing.name = name;
            existing.color = color;
        } else {
            self.groups.push(TabGroup { id, name, color });
        }
    }

    /// Returns IDs of inactive background tabs eligible for sleeping/hibernation.
    pub fn hibernation_candidates(&self, timeout_minutes: u64, now: DateTime<Utc>) -> Vec<TabId> {
        if timeout_minutes == 0 {
            return Vec::new();
        }
        let threshold_secs = (timeout_minutes as i64) * 60;
        self.tabs
            .iter()
            .filter(|t| {
                Some(&t.id) != self.active_tab_id.as_ref()
                    && !t.is_sleeping
                    && !t.is_pinned
                    && !t.is_audio_playing
                    && !t.url.starts_with("about:")
                    && (now - t.last_active).num_seconds() >= threshold_secs
            })
            .map(|t| t.id.clone())
            .collect()
    }

    /// Returns oldest loaded background tab IDs to evict when loaded WebViews exceed `max_loaded`.
    pub fn lru_eviction_candidates(
        &self,
        max_loaded: usize,
        loaded_ids: &HashSet<String>,
    ) -> Vec<TabId> {
        self.lru_eviction_candidates_excluding(max_loaded, loaded_ids, None)
    }

    /// Returns oldest loaded background tab IDs to evict, excluding `protected_id` (e.g. Split View partner).
    pub fn lru_eviction_candidates_excluding(
        &self,
        max_loaded: usize,
        loaded_ids: &HashSet<String>,
        protected_id: Option<&str>,
    ) -> Vec<TabId> {
        if max_loaded == 0 || loaded_ids.len() <= max_loaded {
            return Vec::new();
        }
        let excess = loaded_ids.len() - max_loaded;
        let mut eligible: Vec<&TabState> = self
            .tabs
            .iter()
            .filter(|t| {
                loaded_ids.contains(&t.id)
                    && Some(&t.id) != self.active_tab_id.as_ref()
                    && protected_id != Some(t.id.as_str())
                    && !t.is_sleeping
                    && !t.is_pinned
                    && !(t.is_audio_playing && !t.is_muted)
            })
            .collect();
        eligible.sort_by_key(|t| t.last_active);
        eligible
            .into_iter()
            .take(excess)
            .map(|t| t.id.clone())
            .collect()
    }

    /// Returns all background tab IDs (including pinned/audio) for manual "Free RAM Now".
    pub fn all_background_sleep_candidates(&self) -> Vec<TabId> {
        self.tabs
            .iter()
            .filter(|t| Some(&t.id) != self.active_tab_id.as_ref() && !t.is_sleeping)
            .map(|t| t.id.clone())
            .collect()
    }

    pub fn to_session_records(&self, window_idx: usize) -> (Vec<SessionGroupRecord>, Vec<SessionTabRecord>) {
        let groups = self
            .groups
            .iter()
            .map(|g| SessionGroupRecord {
                id: g.id.clone(),
                name: g.name.clone(),
                color: g.color.clone(),
            })
            .collect();

        let tabs = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| SessionTabRecord {
                window_idx,
                tab_order: i,
                url: t.url.clone(),
                title: t.title.clone(),
                favicon: t.favicon.clone(),
                pinned: t.is_pinned,
                group_id: t.group_id.clone(),
                is_sleeping: t.is_sleeping,
                active: self.active_tab_id.as_deref() == Some(&t.id),
            })
            .collect();

        (groups, tabs)
    }
}
