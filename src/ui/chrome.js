(() => {
  const send = (payload) => {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify(payload));
    }
  };

  let state = null;
  let acItems = [];
  let acSelected = -1;
  let omniboxFocused = false;
  let findBarOpen = false;
  let modalOpen = false;
  let dropdownHeight = 0;
  let rightOverlayWidth = 0;
  let dragTabId = null;
  let knownTabIds = new Set();
  let initialRenderDone = false;
  let lastActiveTabId = null;
  let notesData = [];
  let activeNoteId = null;
  let paletteItems = [];
  let paletteSelected = 0;

  const $ = (id) => document.getElementById(id);

  // Crisp rounded-stroke inline SVGs
  const SVG = {
    globe: `<svg class="svg-icon sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>`,
    compass: `<svg class="svg-icon sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><polygon points="16.24 7.76 14.12 14.12 7.76 16.24 9.88 9.88 16.24 7.76"/></svg>`,
    lock: `<svg class="svg-icon sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>`,
    unlock: `<svg class="svg-icon sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/></svg>`,
    warn: `<svg class="svg-icon sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>`,
    starOutline: `<svg class="svg-icon sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/></svg>`,
    starFilled: `<svg class="svg-icon sm" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/></svg>`,
    reload: `<svg class="svg-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/></svg>`,
    stop: `<svg class="svg-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>`,
    volOn: `<svg class="svg-icon xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/></svg>`,
    volMute: `<svg class="svg-icon xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="23" y1="9" x2="17" y2="15"/><line x1="17" y1="9" x2="23" y2="15"/></svg>`,
    moon: `<svg class="svg-icon xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>`,
    winMax: `<rect x="1.5" y="1.5" width="7" height="7" fill="none" stroke="currentColor" stroke-width="1.1"/>`,
    winRestore: `<rect x="1.5" y="3" width="5.5" height="5.5" fill="none" stroke="currentColor" stroke-width="1.1"/><polyline points="3,3 3,1.5 8.5,1.5 8.5,7 7,7" fill="none" stroke="currentColor" stroke-width="1.1"/>`,
  };

  function syncOverlay() {
    send({
      cmd: "set_overlay_state",
      modal_open: modalOpen,
      dropdown_height: dropdownHeight,
      find_bar_open: findBarOpen,
      right_overlay_width: rightOverlayWidth,
    });
  }

  function showToast(message) {
    if (!message) return;
    const container = $("toast-container");
    const el = document.createElement("div");
    el.className = "toast";
    el.textContent = message;
    container.appendChild(el);
    setTimeout(() => {
      el.classList.add("toast-out");
      setTimeout(() => el.remove(), 220);
    }, 3200);
  }

  function activeTab() {
    if (!state || !state.tabs) return null;
    return state.tabs.find((t) => t.id === state.active_tab_id) || null;
  }

  function groupFor(gid) {
    if (!state || !gid) return null;
    return state.groups.find((g) => g.id === gid) || null;
  }

  function applyTheme() {
    if (!state) return;
    document.body.classList.remove("theme-dark", "theme-light", "theme-system");
    document.body.classList.add(`theme-${state.theme || "dark"}`);
    document.body.classList.toggle("is-private", !!state.is_private);
    document.body.classList.toggle("is-maximized", !!state.is_maximized);
    document.body.classList.toggle("is-fullscreen", !!state.is_fullscreen);
    const isVert = state.tab_layout === "vertical";
    document.body.classList.toggle("layout-vertical", isVert);
    document.body.classList.toggle("layout-horizontal", !isVert);
    document.body.classList.toggle("has-bookmarks-bar", !!state.show_bookmarks_bar);
    if (state.accent_color) {
      document.documentElement.style.setProperty("--rp-accent", state.accent_color);
    }

    document.querySelectorAll(".max-icon").forEach((svg) => {
      svg.innerHTML = state.is_maximized ? SVG.winRestore : SVG.winMax;
    });
    document.querySelectorAll(".win-max").forEach((btn) => {
      btn.title = state.is_maximized ? "Restore" : "Maximize";
    });

    $("private-pill").classList.toggle("hidden", !state.is_private);
    const goonEnabled = state.goon_corner_enabled !== false;
    const curTab = activeTab();
    const isGoonActive = curTab && curTab.url.startsWith("about:goon");
    $("btn-goon-corner-horiz").classList.toggle("hidden", !goonEnabled);
    $("btn-goon-corner-horiz").classList.toggle("active", !!isGoonActive);
    $("btn-goon-corner-vert").classList.toggle("hidden", !goonEnabled);

    $("tab-bar-horizontal").classList.toggle("hidden", isVert);
    $("tab-sidebar-vertical").classList.toggle("hidden", !isVert);
    $("vert-window-controls").classList.toggle("hidden", !isVert);
    $("vert-drag-spacer").classList.toggle("hidden", !isVert);
    $("tab-sidebar-vertical").style.width = `${state.sidebar_width || 240}px`;
    $("bookmarks-bar").classList.toggle("hidden", !state.show_bookmarks_bar);

    // Compact Mode & Notes Panel & Split View State
    const compactHidden = !!state.compact_mode && !state.compact_reveal;
    document.body.classList.toggle("compact-hidden", compactHidden);
    $("compact-hover-zone").classList.toggle("hidden", !compactHidden);
    $("notes-panel").classList.toggle("hidden", !state.notes_panel_open);

    // Workspace indicator pill
    const ws = groupFor(state.active_workspace);
    const wsDot = $("workspace-dot");
    const wsLabel = $("workspace-label");
    if (ws) {
      wsDot.style.background = ws.color;
      wsLabel.textContent = ws.name;
    } else if (state.active_workspace === "goon_corner") {
      wsDot.style.background = "#c084fc";
      wsLabel.textContent = "Goon";
    } else {
      wsDot.style.background = "var(--rp-accent)";
      wsLabel.textContent = "All";
    }

    updateSplitDivider();

    renderPanicOverlay(
      !!state.panic_active,
      state.panic_decoy_title || "rust-analyzer — cargo check --workspace",
      state.panic_decoy_mode || "terminal"
    );
  }

  function updateSplitDivider() {
    const div = $("split-divider");
    if (!state || !state.split_tab_id || state.split_tab_id === state.active_tab_id) {
      div.classList.add("hidden");
      return;
    }
    const isVert = state.tab_layout === "vertical";
    const compactHidden = !!state.compact_mode && !state.compact_reveal;
    const framePad = state.is_maximized ? 0 : 4;
    const leftX = compactHidden ? framePad : (isVert ? (state.sidebar_width || 240) : framePad);
    const topY = compactHidden
      ? 6
      : (isVert ? 44 : 86) + (state.show_bookmarks_bar ? 30 : 0) + (findBarOpen ? 42 : 0);
    const notesW = state.notes_panel_open ? 320 : 0;
    const contentW = Math.max(120, window.innerWidth - leftX - framePad - notesW);
    const ratio = Math.max(0.25, Math.min(0.75, state.split_ratio || 0.5));
    const x = leftX + Math.round((contentW - 6) * ratio);
    div.style.left = `${x}px`;
    div.style.top = `${topY}px`;
    div.style.bottom = `${framePad}px`;
    div.classList.remove("hidden");
  }

  function renderPanicOverlay(active, title, mode) {
    const ov = $("panic-overlay");
    ov.classList.toggle("hidden", !active);
    if (!active) return;
    $("panic-title").textContent = title;
    const body = $("panic-body");
    if (mode === "docs") {
      body.textContent = `Crate std :: Module std::collections\n\nStruct std::collections::HashMap<K, V, S = RandomState>\n\npub struct HashMap<K, V, S = RandomState> { /* private fields */ }\n\nA hash map implemented with quadratic probing and SIMD lookup.\nBy default, HashMap uses a hashing algorithm selected to provide resistance against HashDoS attacks.\n\nExamples:\nuse std::collections::HashMap;\nlet mut review_scores = HashMap::new();\nreview_scores.insert("Blue Jasmine", 9);\nreview_scores.insert("The Adventures of Tintin", 8);`;
    } else if (mode === "spreadsheet") {
      body.textContent = `Q4 Infrastructure Cost Ledger (USD)\n------------------------------------------------------------\nService               Region        Monthly      Status\n------------------------------------------------------------\ncompute-worker-pool   eu-central-1  $1,420.00    Healthy\nsqlite-backup-s3      eu-west-1     $  184.50    Synced\nedge-cdn-cache        global        $  612.80    Nominal\nci-runner-x86_64      us-east-1     $  495.00    Active\n------------------------------------------------------------\nTotal Projected                     $2,712.30    On Budget`;
    } else {
      body.textContent = `$ cargo check --workspace --all-targets\n   Checking core-runtime v0.4.2 (/workspace/crates/core-runtime)\n   Checking async-io v0.2.9 (/workspace/crates/async-io)\n   Checking storage-wal v0.1.7 (/workspace/crates/storage-wal)\n   Checking ipc-protocol v0.3.1 (/workspace/crates/ipc-protocol)\n    Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 1.84s\n\n$ cargo test --lib\nrunning 24 tests\ntest storage::wal::tests::checkpoint_integrity ... ok\ntest net::tls::tests::alpn_negotiation ... ok\ntest scheduler::tests::work_stealing_balance ... ok\ntest result: ok. 24 passed; 0 failed; 0 ignored; 0 measured`;
    }
  }

  function createTabNode(tab, idx, isNew) {
    const el = document.createElement("div");
    el.className = "tab-item";
    if (isNew) el.classList.add("tab-enter");
    if (tab.id === state.active_tab_id) el.classList.add("active");
    if (tab.is_pinned) el.classList.add("pinned");
    if (tab.is_sleeping) el.classList.add("sleeping");
    el.draggable = true;
    el.dataset.tabId = tab.id;
    el.dataset.tabIndex = String(idx);
    el.title = tab.title || tab.url;

    const iconWrap = document.createElement("div");
    iconWrap.className = "tab-icon-wrap";
    if (tab.is_loading && !tab.is_sleeping) {
      const sp = document.createElement("div");
      sp.className = "tab-spinner";
      iconWrap.appendChild(sp);
    } else if (tab.favicon) {
      const img = document.createElement("img");
      img.className = "tab-favicon";
      img.src = tab.favicon;
      img.onerror = () => {
        iconWrap.innerHTML = SVG.globe;
      };
      iconWrap.appendChild(img);
    } else {
      iconWrap.innerHTML = tab.url.startsWith("about:") ? SVG.compass : SVG.globe;
    }
    el.appendChild(iconWrap);

    if (!tab.is_pinned || state.tab_layout === "vertical") {
      const title = document.createElement("span");
      title.className = "tab-title";
      title.textContent = tab.title || tab.url || "New Tab";
      el.appendChild(title);
    }

    if (state.split_tab_id && state.split_tab_id === tab.id) {
      const sdot = document.createElement("span");
      sdot.className = "tab-split-dot";
      sdot.title = "Active in right Split View pane";
      el.appendChild(sdot);
    }

    if (tab.is_sleeping) {
      const sl = document.createElement("span");
      sl.className = "tab-badge-btn";
      sl.innerHTML = SVG.moon;
      sl.title = "Sleeping tab (click to wake)";
      el.appendChild(sl);
    }

    if (tab.is_audio_playing || tab.is_muted) {
      const muteBtn = document.createElement("button");
      muteBtn.className = "tab-badge-btn" + (tab.is_muted ? " muted" : "");
      muteBtn.innerHTML = tab.is_muted ? SVG.volMute : SVG.volOn;
      muteBtn.title = tab.is_muted ? "Unmute tab" : "Mute tab";
      muteBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        send({ cmd: "toggle_mute_tab", tab_id: tab.id });
      });
      el.appendChild(muteBtn);
    }

    if (!tab.is_pinned) {
      const closeBtn = document.createElement("button");
      closeBtn.className = "tab-close";
      closeBtn.textContent = "✕";
      closeBtn.title = "Close Tab (Ctrl+W)";
      closeBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        send({ cmd: "close_tab", tab_id: tab.id });
      });
      el.appendChild(closeBtn);
    }

    const grp = groupFor(tab.group_id);
    if (grp) {
      const bar = document.createElement("div");
      bar.className = "tab-group-bar";
      bar.style.background = grp.color;
      el.appendChild(bar);
    } else if (tab.group_id === "goon_corner") {
      const bar = document.createElement("div");
      bar.className = "tab-group-bar";
      bar.style.background = "#c084fc";
      el.appendChild(bar);
    }

    el.addEventListener("click", () => send({ cmd: "select_tab", tab_id: tab.id }));
    el.addEventListener("mousedown", (e) => {
      if (e.button === 1) e.preventDefault();
    });
    el.addEventListener("auxclick", (e) => {
      if (e.button === 1) {
        e.preventDefault();
        e.stopPropagation();
        send({ cmd: "close_tab", tab_id: tab.id });
      }
    });
    el.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      openTabContextMenu(e.clientX, e.clientY, tab);
    });

    el.addEventListener("dragstart", (e) => {
      dragTabId = tab.id;
      e.dataTransfer.effectAllowed = "move";
    });
    el.addEventListener("dragover", (e) => {
      e.preventDefault();
      el.classList.add("drag-over");
    });
    el.addEventListener("dragleave", () => el.classList.remove("drag-over"));
    el.addEventListener("drop", (e) => {
      e.preventDefault();
      el.classList.remove("drag-over");
      if (dragTabId && dragTabId !== tab.id) {
        send({ cmd: "reorder_tab", tab_id: dragTabId, to_index: idx });
      }
      dragTabId = null;
    });

    return el;
  }

  function renderTabs() {
    if (!state) return;
    const horiz = $("tabs-scroll-container");
    const vert = $("tabs-vertical-container");
    const prevScroll = horiz.scrollLeft;
    horiz.innerHTML = "";
    vert.innerHTML = "";

    const nextKnown = new Set();
    const wsFilter = state.active_workspace;
    const visibleTabs = state.tabs
      .map((tab, idx) => ({ tab, idx }))
      .filter(({ tab }) =>
        !wsFilter ||
        tab.group_id === wsFilter ||
        tab.id === state.active_tab_id ||
        tab.id === state.split_tab_id
      );

    if (state.tab_layout !== "vertical") {
      let activeNode = null;
      visibleTabs.forEach(({ tab, idx }) => {
        const isNew = initialRenderDone && !knownTabIds.has(tab.id);
        nextKnown.add(tab.id);
        const node = createTabNode(tab, idx, isNew);
        if (tab.id === state.active_tab_id) activeNode = node;
        horiz.appendChild(node);
      });
      horiz.scrollLeft = prevScroll;
      if (activeNode && state.active_tab_id !== lastActiveTabId) {
        activeNode.scrollIntoView({ block: "nearest", inline: "nearest" });
      }
      lastActiveTabId = state.active_tab_id;
      requestAnimationFrame(updateTabOverflowButtons);
    } else {
      const grouped = new Map();
      const ungrouped = [];
      visibleTabs.forEach(({ tab, idx }) => {
        nextKnown.add(tab.id);
        if (tab.group_id) {
          if (!grouped.has(tab.group_id)) grouped.set(tab.group_id, []);
          grouped.get(tab.group_id).push({ tab, idx });
        } else {
          ungrouped.push({ tab, idx });
        }
      });

      ungrouped.forEach(({ tab, idx }) => {
        const isNew = initialRenderDone && !knownTabIds.has(tab.id);
        vert.appendChild(createTabNode(tab, idx, isNew));
      });
      for (const grp of state.groups) {
        const items = grouped.get(grp.id);
        if (!items || items.length === 0) continue;
        const hdr = document.createElement("div");
        hdr.className = "vert-group-header";
        hdr.innerHTML = `<span class="vert-group-dot" style="background:${grp.color}"></span><span>${escapeHtml(grp.name)} (${items.length})</span>`;
        vert.appendChild(hdr);
        items.forEach(({ tab, idx }) => {
          const isNew = initialRenderDone && !knownTabIds.has(tab.id);
          vert.appendChild(createTabNode(tab, idx, isNew));
        });
      }
      const goonItems = grouped.get("goon_corner");
      if (goonItems && goonItems.length > 0) {
        const hdr = document.createElement("div");
        hdr.className = "vert-group-header";
        hdr.innerHTML = `<span class="vert-group-dot" style="background:#c084fc"></span><span>Goon Corner (${goonItems.length})</span>`;
        vert.appendChild(hdr);
        goonItems.forEach(({ tab, idx }) => {
          const isNew = initialRenderDone && !knownTabIds.has(tab.id);
          vert.appendChild(createTabNode(tab, idx, isNew));
        });
      }
    }
    knownTabIds = nextKnown;
    initialRenderDone = true;
  }

  function updateTabOverflowButtons() {
    const c = $("tabs-scroll-container");
    const overflow = c.scrollWidth > c.clientWidth + 4;
    $("tab-scroll-left").classList.toggle("hidden", !overflow);
    $("tab-scroll-right").classList.toggle("hidden", !overflow);
  }

  function renderToolbar() {
    const tab = activeTab();
    if (!tab) return;

    $("btn-back").disabled = !tab.can_go_back;
    $("btn-forward").disabled = !tab.can_go_forward;
    const loading = tab.is_loading && !tab.is_sleeping;
    $("btn-reload").innerHTML = loading ? SVG.stop : SVG.reload;
    $("btn-reload").title = loading ? "Stop (Esc)" : "Reload (Ctrl+R)";
    const pbar = $("page-progress-bar");
    if (pbar) {
      if (loading) {
        pbar.classList.remove("done");
        pbar.classList.add("loading");
      } else if (pbar.classList.contains("loading")) {
        pbar.classList.remove("loading");
        pbar.classList.add("done");
        setTimeout(() => pbar.classList.remove("done"), 260);
      }
    }

    if (!omniboxFocused) {
      $("omnibox-input").value = tab.url === "about:newtab" ? "" : tab.url;
    }

    const secBtn = $("btn-security");
    secBtn.classList.remove("secure", "insecure");
    if (tab.url.startsWith("about:") || tab.url.startsWith("rustplorer://")) {
      secBtn.innerHTML = SVG.compass;
    } else if (tab.mixed_content) {
      secBtn.innerHTML = SVG.warn;
      secBtn.classList.add("insecure");
    } else if (tab.is_https) {
      secBtn.innerHTML = SVG.lock;
      secBtn.classList.add("secure");
    } else {
      secBtn.innerHTML = SVG.unlock;
      secBtn.classList.add("insecure");
    }

    const zoomPct = Math.round((tab.zoom_level || 1) * 100);
    $("btn-zoom-pill").textContent = `${zoomPct}%`;
    $("btn-zoom-pill").classList.toggle("hidden", zoomPct === 100);

    $("btn-reader").classList.toggle("active", !!tab.is_reader_mode);
    $("btn-split-view").classList.toggle("active", !!(state.split_tab_id && state.split_tab_id !== state.active_tab_id));
    $("btn-force-dark").classList.toggle("active", !!state.active_force_dark);
    $("btn-notes").classList.toggle("active", !!state.notes_panel_open);
    const starBtn = $("btn-bookmark-star");
    starBtn.innerHTML = state.active_is_bookmarked ? SVG.starFilled : SVG.starOutline;
    starBtn.classList.toggle("starred", !!state.active_is_bookmarked);

    const sc = $("shield-count");
    sc.textContent = String(tab.blocked_count || 0);
    sc.classList.toggle("hidden", !tab.blocked_count);

    const ramBadge = $("ram-badge");
    const sleeping = state.sleeping_tabs_count || 0;
    ramBadge.textContent = String(sleeping);
    ramBadge.classList.toggle("hidden", sleeping === 0);
    const liveMb = state.live_ram_mb || 0;
    const procs = state.live_process_count || 1;
    $("btn-ram-saver").title = `RAM Saver (${liveMb} MB · ${procs} proc · ${sleeping} sleeping) · Ctrl+Shift+M`;

    const dlBadge = $("downloads-badge");
    dlBadge.textContent = String(state.active_downloads_count || 0);
    dlBadge.classList.toggle("hidden", !state.active_downloads_count);

    // Bookmarks Toolbar
    const bmBar = $("bookmarks-bar");
    bmBar.innerHTML = "";
    (state.toolbar_bookmarks || []).forEach((bm) => {
      const btn = document.createElement("button");
      btn.className = "bm-bar-item";
      btn.textContent = bm.title || bm.url;
      btn.title = bm.url;
      btn.addEventListener("click", () => send({ cmd: "navigate", url: bm.url }));
      btn.addEventListener("mousedown", (e) => {
        if (e.button === 1) e.preventDefault();
      });
      btn.addEventListener("auxclick", (e) => {
        if (e.button === 1) {
          e.preventDefault();
          send({ cmd: "new_tab", url: bm.url, group_id: null, active: !!e.shiftKey });
        }
      });
      bmBar.appendChild(btn);
    });
  }

  function renderAutocomplete() {
    const dd = $("omnibox-dropdown");
    if (!omniboxFocused || acItems.length === 0) {
      dd.classList.add("hidden");
      if (dropdownHeight !== 0) {
        dropdownHeight = 0;
        syncOverlay();
      }
      return;
    }

    dd.innerHTML = "";
    acItems.forEach((item, i) => {
      const row = document.createElement("div");
      row.className = "ac-row" + (i === acSelected ? " selected" : "");
      row.innerHTML = `
        <span class="ac-kind ${item.kind}">${escapeHtml(item.kind.replace("_", " "))}</span>
        <div class="ac-text">
          <div class="ac-title">${escapeHtml(item.title)}</div>
          <div class="ac-sub">${escapeHtml(item.subtitle)}</div>
        </div>
      `;
      row.addEventListener("mousedown", (e) => {
        if (e.button === 1) {
          e.preventDefault();
          if (item.kind !== "search_shortcut" && item.url) {
            closeOmniboxDropdown();
            send({ cmd: "new_tab", url: item.url, group_id: null, active: !!e.shiftKey });
            $("omnibox-input").blur();
          }
          return;
        }
        if (e.button === 0) {
          e.preventDefault();
          pickAutocomplete(item);
        }
      });
      dd.appendChild(row);
    });
    dd.classList.remove("hidden");

    const rect = dd.getBoundingClientRect();
    const needed = Math.min(370, Math.ceil(rect.height + 12));
    if (dropdownHeight !== needed) {
      dropdownHeight = needed;
      syncOverlay();
    }
  }

  function pickAutocomplete(item) {
    closeOmniboxDropdown();
    if (item.kind === "search_shortcut") {
      $("omnibox-input").value = item.url;
      $("omnibox-input").focus();
      return;
    }
    if (item.tab_id) {
      send({ cmd: "select_tab", tab_id: item.tab_id });
    } else {
      send({ cmd: "navigate", url: item.url });
    }
    $("omnibox-input").blur();
  }

  function closeOmniboxDropdown() {
    acItems = [];
    acSelected = -1;
    $("omnibox-dropdown").classList.add("hidden");
    if (dropdownHeight !== 0) {
      dropdownHeight = 0;
      syncOverlay();
    }
  }

  function closeAllMenus() {
    $("app-menu").classList.add("hidden");
    $("tab-context-menu").classList.add("hidden");
    $("history-popup").classList.add("hidden");
    $("workspace-menu").classList.add("hidden");
    const needSync = rightOverlayWidth !== 0 || modalOpen;
    rightOverlayWidth = 0;
    if (!$("modal-backdrop").classList.contains("hidden")) {
      if (needSync) syncOverlay();
      return;
    }
    if (needSync) {
      modalOpen = false;
      syncOverlay();
    }
  }

  function openModal(cardId) {
    closeOmniboxDropdown();
    $("app-menu").classList.add("hidden");
    $("tab-context-menu").classList.add("hidden");
    $("history-popup").classList.add("hidden");
    $("workspace-menu").classList.add("hidden");
    rightOverlayWidth = 0;
    document.querySelectorAll(".modal-card").forEach((c) => c.classList.add("hidden"));
    $(cardId).classList.remove("hidden");
    $("modal-backdrop").classList.remove("hidden");
    modalOpen = true;
    syncOverlay();
  }

  function closeModals() {
    $("modal-backdrop").classList.add("hidden");
    document.querySelectorAll(".modal-card").forEach((c) => c.classList.add("hidden"));
    modalOpen = false;
    syncOverlay();
  }

  function openRamModal() {
    const liveMb = state?.live_ram_mb ?? 0;
    const loaded = state?.loaded_tabs_count ?? 0;
    const sleeping = state?.sleeping_tabs_count ?? 0;
    $("ram-stats-box").innerHTML = `
      <div><div class="ram-stat-val">${liveMb} MB</div><div class="ram-stat-lbl">Live Total RAM</div></div>
      <div><div class="ram-stat-val">${loaded}</div><div class="ram-stat-lbl">Loaded WebViews</div></div>
      <div><div class="ram-stat-val">${sleeping}</div><div class="ram-stat-lbl">Sleeping (0 MB)</div></div>
    `;
    $("ram-max-tabs").value = String(state?.max_loaded_tabs ?? 2);
    $("ram-lazy-bg").checked = state?.lazy_background_tabs !== false;
    openModal("modal-ram");
  }

  function openTabContextMenu(x, y, tab) {
    const menu = $("tab-context-menu");
    menu.innerHTML = "";
    const add = (label, fn) => {
      const b = document.createElement("button");
      b.className = "menu-item";
      b.textContent = label;
      b.addEventListener("click", () => {
        menu.classList.add("hidden");
        modalOpen = false;
        syncOverlay();
        fn();
      });
      menu.appendChild(b);
    };
    add(tab.is_pinned ? "Unpin Tab" : "Pin Tab", () =>
      send({ cmd: "toggle_pin_tab", tab_id: tab.id })
    );
    add("Duplicate Tab", () => send({ cmd: "duplicate_tab", tab_id: tab.id }));
    add(tab.is_muted ? "Unmute Tab" : "Mute Tab", () =>
      send({ cmd: "toggle_mute_tab", tab_id: tab.id })
    );
    if (state.active_tab_id !== tab.id) {
      add(
        state.split_tab_id === tab.id ? "Close from Split View" : "Open in Split View (Side-by-Side)",
        () => {
          if (state.split_tab_id === tab.id) send({ cmd: "close_split_view" });
          else send({ cmd: "toggle_split_view", partner_tab_id: tab.id });
        }
      );
      add("Put Tab to Sleep (Free RAM)", () => send({ cmd: "sleep_tab", tab_id: tab.id }));
    } else if (state.split_tab_id) {
      add("Swap Split View Panes", () => send({ cmd: "swap_split_panes" }));
      add("Close Split View", () => send({ cmd: "close_split_view" }));
    }

    const sep = document.createElement("div");
    sep.className = "menu-sep";
    menu.appendChild(sep);

    add("Remove from Group", () =>
      send({ cmd: "assign_tab_group", tab_id: tab.id, group_id: null })
    );
    (state.groups || []).forEach((g) => {
      add(`Move to "${g.name}"`, () =>
        send({ cmd: "assign_tab_group", tab_id: tab.id, group_id: g.id })
      );
    });
    add(`Move to "Goon Corner"`, () =>
      send({ cmd: "assign_tab_group", tab_id: tab.id, group_id: "goon_corner" })
    );

    const sep2 = document.createElement("div");
    sep2.className = "menu-sep";
    menu.appendChild(sep2);
    add("Close Tab", () => send({ cmd: "close_tab", tab_id: tab.id }));

    menu.style.left = `${Math.min(x, window.innerWidth - 240)}px`;
    menu.style.top = `${Math.min(y, window.innerHeight - 320)}px`;
    menu.classList.remove("hidden");
    modalOpen = true;
    syncOverlay();
  }

  function openHistoryPopup(btnEl, forward) {
    if (!state || !state.active_history_stack) return;
    const stack = state.active_history_stack;
    const cur = state.active_history_index || 0;
    const items = [];
    if (forward) {
      for (let i = cur + 1; i < stack.length; i++) items.push({ i, entry: stack[i] });
    } else {
      for (let i = cur - 1; i >= 0; i--) items.push({ i, entry: stack[i] });
    }
    if (items.length === 0) return;

    const popup = $("history-popup");
    popup.innerHTML = "";
    items.forEach(({ i, entry }) => {
      const b = document.createElement("button");
      b.className = "menu-item";
      b.textContent = entry.title || entry.url;
      b.title = entry.url;
      b.addEventListener("click", () => {
        popup.classList.add("hidden");
        modalOpen = false;
        syncOverlay();
        send({ cmd: "jump_history", index: i });
      });
      popup.appendChild(b);
    });
    const rect = btnEl.getBoundingClientRect();
    popup.style.left = `${rect.left}px`;
    popup.style.top = `${rect.bottom + 4}px`;
    popup.classList.remove("hidden");
    modalOpen = true;
    syncOverlay();
  }

  function openBookmarkModal() {
    const tab = activeTab();
    if (!tab) return;
    $("bm-title").value = tab.title || tab.url;
    $("bm-tags").value = "";
    openModal("modal-bookmark");
    $("bm-title").focus();
  }

  function openShieldModal() {
    const tab = activeTab();
    if (!tab) return;
    const details = $("shield-details");
    const status = tab.is_https
      ? tab.mixed_content
        ? "Mixed Content Detected"
        : "Secure HTTPS Connection"
      : "Unencrypted HTTP Connection";
    details.innerHTML = `
      <p><strong>Host:</strong> ${escapeHtml(state.active_host || "Internal Page")}</p>
      <p><strong>Connection:</strong> ${status}</p>
      <p><strong>Trackers &amp; Ads Blocked:</strong> ${tab.blocked_count || 0}</p>
      <p><strong>Privacy Shield:</strong> ${state.active_host_whitelisted ? "Paused for this site" : "Active"}</p>
    `;
    $("btn-toggle-whitelist").textContent = state.active_host_whitelisted
      ? "Enable Shield for Site"
      : "Disable Shield for Site";
    $("btn-toggle-whitelist").disabled = !state.active_host;
    openModal("modal-shield");
  }

  function openTabSearchModal() {
    openModal("modal-tab-search");
    const input = $("tab-search-input");
    input.value = "";
    renderTabSearchList("");
    input.focus();
  }

  function openWorkspaceMenu(anchorEl) {
    const menu = $("workspace-menu");
    menu.innerHTML = "";
    const addWs = (label, wsId, color) => {
      const b = document.createElement("button");
      b.className = "menu-item";
      const isCur = (state?.active_workspace || null) === wsId;
      b.innerHTML = `<span style="display:flex;align-items:center;gap:8px;"><span class="vert-group-dot" style="background:${color}"></span>${escapeHtml(label)}</span>${isCur ? '<span class="kbd">Active</span>' : ""}`;
      b.addEventListener("click", () => {
        menu.classList.add("hidden");
        modalOpen = false;
        syncOverlay();
        send({ cmd: "switch_workspace", workspace_id: wsId });
      });
      menu.appendChild(b);
    };
    addWs("All Spaces", null, "var(--rp-accent)");
    (state?.groups || []).forEach((g) => addWs(g.name, g.id, g.color));
    addWs("Goon Corner", "goon_corner", "#c084fc");
    const rect = anchorEl.getBoundingClientRect();
    menu.style.left = `${rect.left}px`;
    menu.style.top = `${rect.bottom + 4}px`;
    menu.classList.remove("hidden");
    modalOpen = true;
    syncOverlay();
  }

  function buildPaletteCatalog() {
    const actions = [
      { kind: "Command", title: "Toggle Split View (Side-by-Side)", kbd: "Ctrl+Alt+S", fn: () => send({ cmd: "toggle_split_view", partner_tab_id: null }) },
      { kind: "Command", title: "Copy Clean URL (Strip Trackers)", kbd: "Ctrl+Shift+U", fn: () => send({ cmd: "copy_clean_url" }) },
      { kind: "Command", title: "Mute / Unmute Active Tab", kbd: "Ctrl+M", fn: () => { const t = activeTab(); if (t) send({ cmd: "toggle_mute_tab", tab_id: t.id }); } },
      { kind: "Command", title: "Swap Split Panes", kbd: "", fn: () => send({ cmd: "swap_split_panes" }) },
      { kind: "Command", title: "Close Split View", kbd: "", fn: () => send({ cmd: "close_split_view" }) },
      { kind: "Command", title: "Toggle Zen Compact Mode", kbd: "Ctrl+Shift+C", fn: () => send({ cmd: "toggle_compact_mode" }) },
      { kind: "Command", title: "Toggle Force Dark Mode (This Site)", kbd: "Alt+Shift+D", fn: () => send({ cmd: "toggle_force_dark" }) },
      { kind: "Command", title: "Toggle Picture-in-Picture (Video)", kbd: "Alt+P", fn: () => send({ cmd: "toggle_pip" }) },
      { kind: "Command", title: "Toggle Quick Notes Side Panel", kbd: "Alt+N", fn: () => send({ cmd: "toggle_notes_panel" }) },
      { kind: "Command", title: "Toggle Vertical / Horizontal Tabs", kbd: "Ctrl+Shift+E", fn: () => send({ cmd: "toggle_tab_layout" }) },
      { kind: "Command", title: "Reader Mode", kbd: "Ctrl+Alt+R", fn: () => send({ cmd: "toggle_reader_mode" }) },
      { kind: "Command", title: "Free Background RAM Now", kbd: "Ctrl+Shift+M", fn: () => send({ cmd: "free_ram_now" }) },
      { kind: "Command", title: "Screenshot Viewport", kbd: "Ctrl+Shift+S", fn: () => send({ cmd: "capture_screenshot", mode: "viewport", region: null, copy_only: false }) },
      { kind: "Command", title: "Screenshot Region", kbd: "", fn: () => send({ cmd: "capture_screenshot", mode: "region", region: null, copy_only: false }) },
      { kind: "Command", title: "Open Goon Corner", kbd: "Ctrl+Shift+G", fn: () => send({ cmd: "open_goon_corner" }) },
      { kind: "Command", title: "Boss-Key Panic Mode", kbd: "F9", fn: () => send({ cmd: "toggle_panic_mode" }) },
      { kind: "Command", title: "New Private Window", kbd: "Ctrl+Shift+P", fn: () => send({ cmd: "new_private_window" }) },
      { kind: "Command", title: "Toggle Bookmarks Bar", kbd: "Ctrl+Shift+B", fn: () => send({ cmd: "toggle_bookmarks_bar" }) },
      { kind: "Command", title: "Open Settings", kbd: "Ctrl+,", fn: () => send({ cmd: "new_tab", url: "about:settings", group_id: null, active: true }) },
      { kind: "Command", title: "Open History", kbd: "Ctrl+H", fn: () => send({ cmd: "new_tab", url: "about:history", group_id: null, active: true }) },
      { kind: "Command", title: "Open Downloads", kbd: "Ctrl+J", fn: () => send({ cmd: "new_tab", url: "about:downloads", group_id: null, active: true }) },
      { kind: "Command", title: "Clear Browsing Data…", kbd: "", fn: () => openModal("modal-clear-data") },
      { kind: "Space", title: "Switch Workspace: All Spaces", kbd: "", fn: () => send({ cmd: "switch_workspace", workspace_id: null }) },
    ];
    (state?.groups || []).forEach((g) => {
      actions.push({
        kind: "Space",
        title: `Switch Workspace: ${g.name}`,
        kbd: "",
        fn: () => send({ cmd: "switch_workspace", workspace_id: g.id }),
      });
    });
    (state?.tabs || []).forEach((t) => {
      actions.push({
        kind: "Tab",
        title: t.title || t.url,
        kbd: t.url.slice(0, 28),
        fn: () => send({ cmd: "select_tab", tab_id: t.id }),
      });
    });
    return actions;
  }

  function renderCommandPalette(q) {
    const needle = q.trim().toLowerCase();
    const list = $("cmd-palette-list");
    list.innerHTML = "";
    paletteItems = buildPaletteCatalog().filter(
      (item) => !needle || item.title.toLowerCase().includes(needle) || item.kind.toLowerCase().includes(needle)
    );
    if (paletteSelected >= paletteItems.length) paletteSelected = 0;
    paletteItems.forEach((item, i) => {
      const row = document.createElement("div");
      row.className = "ac-row" + (i === paletteSelected ? " selected" : "");
      row.innerHTML = `
        <span class="ac-kind ${item.kind === "Tab" ? "open_tab" : ""}">${escapeHtml(item.kind)}</span>
        <div class="ac-text"><div class="ac-title">${escapeHtml(item.title)}</div></div>
        ${item.kbd ? `<span class="cmd-kbd">${escapeHtml(item.kbd)}</span>` : ""}
      `;
      row.addEventListener("click", () => {
        closeModals();
        item.fn();
      });
      list.appendChild(row);
    });
  }

  function openCommandPalette() {
    openModal("modal-command-palette");
    paletteSelected = 0;
    const inp = $("cmd-palette-input");
    inp.value = "";
    renderCommandPalette("");
    inp.focus();
  }

  function renderNotesList() {
    const list = $("notes-list");
    list.innerHTML = "";
    notesData.forEach((n) => {
      const el = document.createElement("div");
      el.className = "note-item" + (n.id === activeNoteId ? " active" : "");
      el.innerHTML = `
        <div class="note-item-title">${escapeHtml(n.title)}</div>
        <div class="note-item-preview">${escapeHtml((n.content || n.source_url || "").replace(/\s+/g, " ").slice(0, 60))}</div>
      `;
      el.addEventListener("click", () => {
        activeNoteId = n.id;
        $("note-title").value = n.title;
        $("note-content").value = n.content;
        $("btn-note-delete").classList.remove("hidden");
        renderNotesList();
      });
      list.appendChild(el);
    });
  }

  function renderTabSearchList(q) {
    const list = $("tab-search-list");
    list.innerHTML = "";
    const needle = q.trim().toLowerCase();
    (state?.tabs || [])
      .filter(
        (t) =>
          !needle ||
          (t.title || "").toLowerCase().includes(needle) ||
          (t.url || "").toLowerCase().includes(needle)
      )
      .forEach((t) => {
        const row = document.createElement("div");
        row.className = "ac-row";
        row.innerHTML = `
          <span class="ac-kind open_tab">${t.is_sleeping ? "Sleep" : "Open"}</span>
          <div class="ac-text">
            <div class="ac-title">${escapeHtml(t.title || t.url)}</div>
            <div class="ac-sub">${escapeHtml(t.url)}</div>
          </div>
        `;
        row.addEventListener("click", () => {
          closeModals();
          send({ cmd: "select_tab", tab_id: t.id });
        });
        list.appendChild(row);
      });
  }

  function openGroupsModal() {
    const list = $("groups-list");
    list.innerHTML = "";
    (state?.groups || []).forEach((g) => {
      const row = document.createElement("div");
      row.className = "group-row";
      row.innerHTML = `<span style="display:flex;align-items:center;gap:8px;"><span class="vert-group-dot" style="background:${g.color}"></span>${escapeHtml(g.name)}</span><span style="color:var(--text-muted);font-size:11px;">Container: ${escapeHtml(g.id)}</span>`;
      list.appendChild(row);
    });
    openModal("modal-groups");
  }

  function openFindBar() {
    findBarOpen = true;
    $("find-bar").classList.remove("hidden");
    syncOverlay();
    $("find-input").focus();
    $("find-input").select();
  }

  function closeFindBar() {
    findBarOpen = false;
    $("find-bar").classList.add("hidden");
    send({ cmd: "close_find_bar" });
  }

  function escapeHtml(s) {
    return String(s || "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  // Frameless Window Drag, Double-Click Maximize, Caption Controls, & 8-Way Resize
  const wireDragRegion = (el) => {
    if (!el) return;
    el.addEventListener("mousedown", (e) => {
      if (e.button === 0 && e.detail === 1) {
        send({ cmd: "window_drag" });
      }
    });
    el.addEventListener("dblclick", (e) => {
      if (e.button === 0) {
        send({ cmd: "window_toggle_maximize" });
      }
    });
  };
  wireDragRegion($("titlebar-drag-spacer"));
  wireDragRegion($("vert-drag-spacer"));

  // Allow dragging from empty background of tab-bar-horizontal or nav-toolbar
  $("tab-bar-horizontal").addEventListener("mousedown", (e) => {
    if (e.target === $("tab-bar-horizontal") && e.button === 0 && e.detail === 1) {
      send({ cmd: "window_drag" });
    }
  });
  $("tab-bar-horizontal").addEventListener("dblclick", (e) => {
    if (e.target === $("tab-bar-horizontal") && e.button === 0) {
      send({ cmd: "window_toggle_maximize" });
    }
  });

  document.querySelectorAll("[data-winctrl]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const act = btn.dataset.winctrl;
      if (act === "min") send({ cmd: "window_minimize" });
      else if (act === "max") send({ cmd: "window_toggle_maximize" });
      else if (act === "close") send({ cmd: "window_close" });
    });
  });

  document.querySelectorAll("[data-resize]").forEach((grip) => {
    grip.addEventListener("mousedown", (e) => {
      if (e.button === 0) {
        e.preventDefault();
        send({ cmd: "window_resize_drag", direction: grip.dataset.resize });
      }
    });
  });

  // Event Wiring + Middle-Click New Tab Helpers
  const wireMiddleNewTab = (el, getUrl, emptyAreaOnly = false) => {
    if (!el) return;
    el.addEventListener("mousedown", (e) => {
      if (e.button !== 1) return;
      if (emptyAreaOnly && e.target.closest(".tab-item, button")) return;
      e.preventDefault();
    });
    el.addEventListener("auxclick", (e) => {
      if (e.button !== 1) return;
      if (emptyAreaOnly && e.target.closest(".tab-item, button")) return;
      e.preventDefault();
      e.stopPropagation();
      const targetUrl = typeof getUrl === "function" ? getUrl() : getUrl;
      send({ cmd: "new_tab", url: targetUrl || null, group_id: null, active: true });
    });
  };

  $("btn-new-tab-horiz").addEventListener("click", () => send({ cmd: "new_tab", url: null, group_id: null, active: true }));
  $("btn-new-tab-vert").addEventListener("click", () => send({ cmd: "new_tab", url: null, group_id: null, active: true }));
  wireMiddleNewTab($("btn-new-tab-horiz"), null);
  wireMiddleNewTab($("btn-new-tab-vert"), null);
  wireMiddleNewTab($("btn-home"), () => "about:newtab");
  wireMiddleNewTab($("tabs-scroll-container"), null, true);
  wireMiddleNewTab($("titlebar-drag-spacer"), null, true);
  wireMiddleNewTab($("tab-bar-horizontal"), null, true);

  $("btn-goon-corner-horiz").addEventListener("click", () => send({ cmd: "open_goon_corner" }));
  $("btn-goon-corner-vert").addEventListener("click", () => send({ cmd: "open_goon_corner" }));
  $("btn-panic-exit").addEventListener("click", () => send({ cmd: "toggle_panic_mode" }));

  const tabsScroll = $("tabs-scroll-container");
  tabsScroll.addEventListener("wheel", (e) => {
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
      e.preventDefault();
      tabsScroll.scrollLeft += e.deltaY;
    }
  }, { passive: false });
  if (typeof ResizeObserver === "function") {
    new ResizeObserver(updateTabOverflowButtons).observe(tabsScroll);
  }
  $("tab-scroll-left").addEventListener("click", () => {
    tabsScroll.scrollBy({ left: -200, behavior: "smooth" });
  });
  $("tab-scroll-right").addEventListener("click", () => {
    tabsScroll.scrollBy({ left: 200, behavior: "smooth" });
  });

  $("btn-back").addEventListener("click", () => send({ cmd: "go_back" }));
  $("btn-forward").addEventListener("click", () => send({ cmd: "go_forward" }));
  $("btn-back").addEventListener("contextmenu", (e) => {
    e.preventDefault();
    openHistoryPopup($("btn-back"), false);
  });
  $("btn-forward").addEventListener("contextmenu", (e) => {
    e.preventDefault();
    openHistoryPopup($("btn-forward"), true);
  });

  $("btn-reload").addEventListener("click", () => {
    const t = activeTab();
    if (t && t.is_loading && !t.is_sleeping) {
      send({ cmd: "stop_loading" });
    } else {
      const rb = $("btn-reload");
      rb.classList.remove("spin-kick");
      void rb.offsetWidth;
      rb.classList.add("spin-kick");
      send({ cmd: "reload", hard: false });
    }
  });
  $("btn-home").addEventListener("click", () => send({ cmd: "go_home" }));

  const omnibox = $("omnibox-input");
  omnibox.addEventListener("focus", () => {
    omniboxFocused = true;
    omnibox.select();
    send({ cmd: "omnibox_query", query: omnibox.value });
  });
  omnibox.addEventListener("blur", () => {
    setTimeout(() => {
      omniboxFocused = false;
      closeOmniboxDropdown();
      renderToolbar();
    }, 120);
  });
  omnibox.addEventListener("input", () => {
    acSelected = -1;
    send({ cmd: "omnibox_query", query: omnibox.value });
  });
  omnibox.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (acItems.length > 0) {
        acSelected = (acSelected + 1) % acItems.length;
        renderAutocomplete();
      }
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (acItems.length > 0) {
        acSelected = (acSelected - 1 + acItems.length) % acItems.length;
        renderAutocomplete();
      }
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (acSelected >= 0 && acItems[acSelected]) {
        pickAutocomplete(acItems[acSelected]);
      } else {
        closeOmniboxDropdown();
        send({ cmd: "navigate", url: omnibox.value });
        omnibox.blur();
      }
    } else if (e.key === "Escape") {
      closeOmniboxDropdown();
      omnibox.blur();
    }
  });

  $("btn-zoom-pill").addEventListener("click", () => send({ cmd: "set_zoom", delta: null, reset: true }));
  $("btn-copy-url").addEventListener("click", () => send({ cmd: "copy_clean_url" }));
  $("btn-reader").addEventListener("click", () => send({ cmd: "toggle_reader_mode" }));
  $("btn-bookmark-star").addEventListener("click", openBookmarkModal);
  $("btn-security").addEventListener("click", openShieldModal);
  $("btn-shield").addEventListener("click", openShieldModal);
  $("btn-ram-saver").addEventListener("click", openRamModal);
  $("btn-downloads").addEventListener("click", () =>
    send({ cmd: "new_tab", url: "about:downloads", group_id: null })
  );
  $("btn-tab-search").addEventListener("click", openTabSearchModal);
  $("btn-layout-toggle").addEventListener("click", () => send({ cmd: "toggle_tab_layout" }));
  $("btn-manage-groups").addEventListener("click", openGroupsModal);
  $("btn-workspace").addEventListener("click", (e) => {
    e.stopPropagation();
    openWorkspaceMenu($("btn-workspace"));
  });
  $("btn-split-view").addEventListener("click", () => send({ cmd: "toggle_split_view", partner_tab_id: null }));
  $("btn-force-dark").addEventListener("click", () => send({ cmd: "toggle_force_dark" }));
  $("btn-notes").addEventListener("click", () => send({ cmd: "toggle_notes_panel" }));

  // Compact Mode hover reveal
  let compactHideTimer = null;
  $("compact-hover-zone").addEventListener("mouseenter", () => {
    clearTimeout(compactHideTimer);
    send({ cmd: "set_compact_reveal", revealed: true });
  });
  const armCompactHide = () => {
    if (!state || !state.compact_mode || !state.compact_reveal) return;
    clearTimeout(compactHideTimer);
    compactHideTimer = setTimeout(() => {
      if (!modalOpen && !omniboxFocused) {
        send({ cmd: "set_compact_reveal", revealed: false });
      }
    }, 650);
  };
  $("tab-bar-horizontal").addEventListener("mouseleave", armCompactHide);
  $("nav-toolbar").addEventListener("mouseleave", armCompactHide);
  $("tab-bar-horizontal").addEventListener("mouseenter", () => clearTimeout(compactHideTimer));
  $("nav-toolbar").addEventListener("mouseenter", () => clearTimeout(compactHideTimer));

  // Quick Notes panel wiring
  $("btn-note-close").addEventListener("click", () => send({ cmd: "toggle_notes_panel" }));
  $("btn-note-new").addEventListener("click", () => {
    activeNoteId = null;
    $("note-title").value = "";
    $("note-content").value = "";
    $("btn-note-delete").classList.add("hidden");
    renderNotesList();
    $("note-title").focus();
  });
  $("btn-note-clip").addEventListener("click", () => {
    const t = activeTab();
    if (!t) return;
    if (!$("note-title").value.trim()) $("note-title").value = t.title || t.url;
    const prev = $("note-content").value;
    $("note-content").value = (prev ? prev + "\n" : "") + t.url;
  });
  $("btn-note-save").addEventListener("click", () => {
    const t = activeTab();
    send({
      cmd: "upsert_note",
      id: activeNoteId,
      title: $("note-title").value,
      content: $("note-content").value,
      source_url: t ? t.url : "",
    });
  });
  $("btn-note-delete").addEventListener("click", () => {
    if (activeNoteId == null) return;
    send({ cmd: "delete_note", id: activeNoteId });
    activeNoteId = null;
    $("note-title").value = "";
    $("note-content").value = "";
    $("btn-note-delete").classList.add("hidden");
  });
  $("notes-search").addEventListener("input", (e) => {
    send({ cmd: "list_notes", query: e.target.value || null });
  });

  // Command Palette wiring
  $("cmd-palette-input").addEventListener("input", (e) => {
    paletteSelected = 0;
    renderCommandPalette(e.target.value);
  });
  $("cmd-palette-input").addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" && paletteItems.length > 0) {
      e.preventDefault();
      paletteSelected = (paletteSelected + 1) % paletteItems.length;
      renderCommandPalette($("cmd-palette-input").value);
    } else if (e.key === "ArrowUp" && paletteItems.length > 0) {
      e.preventDefault();
      paletteSelected = (paletteSelected - 1 + paletteItems.length) % paletteItems.length;
      renderCommandPalette($("cmd-palette-input").value);
    } else if (e.key === "Enter" && paletteItems[paletteSelected]) {
      e.preventDefault();
      const act = paletteItems[paletteSelected];
      closeModals();
      act.fn();
    }
  });

  $("btn-menu").addEventListener("click", (e) => {
    e.stopPropagation();
    $("app-menu")?.classList.add("hidden");
    modalOpen = false;
    rightOverlayWidth = 0;
    syncOverlay();
    send({ cmd: "toggle_app_menu" });
  });

  document.querySelectorAll("[data-menu]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const action = btn.dataset.menu;
      $("app-menu").classList.add("hidden");
      modalOpen = false;
      rightOverlayWidth = 0;
      syncOverlay();
      switch (action) {
        case "command_palette": openCommandPalette(); break;
        case "split_view": send({ cmd: "toggle_split_view", partner_tab_id: null }); break;
        case "swap_split": send({ cmd: "swap_split_panes" }); break;
        case "compact_mode": send({ cmd: "toggle_compact_mode" }); break;
        case "force_dark": send({ cmd: "toggle_force_dark" }); break;
        case "pip": send({ cmd: "toggle_pip" }); break;
        case "notes_panel": send({ cmd: "toggle_notes_panel" }); break;
        case "new_tab": send({ cmd: "new_tab", url: null, group_id: null, active: true }); break;
        case "new_window": send({ cmd: "new_window" }); break;
        case "new_private": send({ cmd: "new_private_window" }); break;
        case "goon_corner": send({ cmd: "open_goon_corner" }); break;
        case "panic_mode": send({ cmd: "toggle_panic_mode" }); break;
        case "free_ram": send({ cmd: "free_ram_now" }); break;
        case "bookmarks": send({ cmd: "new_tab", url: "about:bookmarks", group_id: null }); break;
        case "toggle_bookmarks_bar": send({ cmd: "toggle_bookmarks_bar" }); break;
        case "history": send({ cmd: "new_tab", url: "about:history", group_id: null }); break;
        case "downloads": send({ cmd: "new_tab", url: "about:downloads", group_id: null }); break;
        case "screenshot_viewport": send({ cmd: "capture_screenshot", mode: "viewport", region: null, copy_only: false }); break;
        case "screenshot_region": send({ cmd: "capture_screenshot", mode: "region", region: null, copy_only: false }); break;
        case "find_in_page": openFindBar(); break;
        case "reader_mode": send({ cmd: "toggle_reader_mode" }); break;
        case "devtools": send({ cmd: "toggle_devtools" }); break;
        case "clear_data": openModal("modal-clear-data"); break;
        case "groups": openGroupsModal(); break;
        case "settings": send({ cmd: "new_tab", url: "about:settings", group_id: null }); break;
      }
    });
  });

  // Modals wiring
  document.querySelectorAll(".modal-close").forEach((b) => b.addEventListener("click", closeModals));
  $("modal-backdrop").addEventListener("click", (e) => {
    if (e.target === $("modal-backdrop")) closeModals();
  });

  $("tab-search-input").addEventListener("input", (e) => renderTabSearchList(e.target.value));

  $("btn-free-ram-now").addEventListener("click", () => {
    send({ cmd: "free_ram_now" });
    closeModals();
  });
  $("btn-mute-bg").addEventListener("click", () => {
    send({ cmd: "mute_all_background" });
    closeModals();
  });
  $("ram-max-tabs").addEventListener("change", (e) => {
    send({ cmd: "set_max_loaded_tabs", max_loaded_tabs: parseInt(e.target.value, 10) });
  });
  $("ram-lazy-bg").addEventListener("change", (e) => {
    send({ cmd: "set_lazy_background_tabs", enabled: !!e.target.checked });
  });

  $("bm-save").addEventListener("click", () => {
    const tab = activeTab();
    if (!tab) return;
    send({
      cmd: "upsert_bookmark",
      title: $("bm-title").value,
      url: tab.url,
      folder: $("bm-folder").value,
      tags: $("bm-tags").value,
    });
    closeModals();
  });
  $("bm-remove").addEventListener("click", () => {
    const tab = activeTab();
    if (!tab) return;
    send({ cmd: "remove_bookmark", url: tab.url, id: null });
    closeModals();
  });

  $("btn-toggle-whitelist").addEventListener("click", () => {
    if (state && state.active_host) {
      send({ cmd: "toggle_site_shield", host: state.active_host });
    }
    closeModals();
  });
  $("btn-open-clear-data").addEventListener("click", () => openModal("modal-clear-data"));

  $("btn-confirm-clear").addEventListener("click", () => {
    send({
      cmd: "clear_browsing_data",
      range: $("clear-range").value,
      history: $("clear-history").checked,
      cookies: $("clear-cookies").checked,
      cache: $("clear-cache").checked,
      downloads: $("clear-downloads").checked,
    });
    closeModals();
  });

  $("btn-add-group").addEventListener("click", () => {
    const name = $("new-group-name").value.trim();
    if (!name) return;
    const id = name.toLowerCase().replace(/[^a-z0-9]+/g, "_");
    send({ cmd: "upsert_group", id, name, color: $("new-group-color").value });
    $("new-group-name").value = "";
    closeModals();
  });

  // Find Bar wiring
  const runFind = () => {
    send({
      cmd: "find_in_page",
      query: $("find-input").value,
      case_sensitive: $("find-case").checked,
      highlight_all: $("find-highlight").checked,
    });
  };
  $("find-input").addEventListener("input", runFind);
  $("find-case").addEventListener("change", runFind);
  $("find-highlight").addEventListener("change", runFind);
  $("btn-find-next").addEventListener("click", () => send({ cmd: "find_next" }));
  $("btn-find-prev").addEventListener("click", () => send({ cmd: "find_prev" }));
  $("btn-find-close").addEventListener("click", closeFindBar);
  $("find-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      send({ cmd: e.shiftKey ? "find_prev" : "find_next" });
    } else if (e.key === "Escape") {
      closeFindBar();
    }
  });

  // Sidebar & Split Divider Resizers
  let resizingSidebar = false;
  let resizingSplit = false;
  $("sidebar-resizer").addEventListener("mousedown", (e) => {
    e.preventDefault();
    resizingSidebar = true;
  });
  $("split-divider").addEventListener("mousedown", (e) => {
    e.preventDefault();
    resizingSplit = true;
    $("split-divider").classList.add("dragging");
  });
  $("split-divider").addEventListener("dblclick", () => {
    send({ cmd: "swap_split_panes" });
  });
  window.addEventListener("mousemove", (e) => {
    if (resizingSidebar) {
      const w = Math.max(160, Math.min(440, e.clientX));
      $("tab-sidebar-vertical").style.width = `${w}px`;
    } else if (resizingSplit && state) {
      const isVert = state.tab_layout === "vertical";
      const compactHidden = !!state.compact_mode && !state.compact_reveal;
      const framePad = state.is_maximized ? 0 : 4;
      const leftX = compactHidden ? framePad : (isVert ? (state.sidebar_width || 240) : framePad);
      const notesW = state.notes_panel_open ? 320 : 0;
      const contentW = Math.max(120, window.innerWidth - leftX - framePad - notesW);
      const ratio = Math.max(0.25, Math.min(0.75, (e.clientX - leftX) / contentW));
      $("split-divider").style.left = `${leftX + Math.round((contentW - 6) * ratio)}px`;
    }
  });
  window.addEventListener("mouseup", (e) => {
    if (resizingSidebar) {
      resizingSidebar = false;
      const w = Math.max(160, Math.min(440, e.clientX));
      send({ cmd: "set_sidebar_width", width: Math.round(w) });
    }
    if (resizingSplit && state) {
      resizingSplit = false;
      $("split-divider").classList.remove("dragging");
      const isVert = state.tab_layout === "vertical";
      const compactHidden = !!state.compact_mode && !state.compact_reveal;
      const framePad = state.is_maximized ? 0 : 4;
      const leftX = compactHidden ? framePad : (isVert ? (state.sidebar_width || 240) : framePad);
      const notesW = state.notes_panel_open ? 320 : 0;
      const contentW = Math.max(120, window.innerWidth - leftX - framePad - notesW);
      const ratio = Math.max(0.25, Math.min(0.75, (e.clientX - leftX) / contentW));
      send({ cmd: "set_split_ratio", ratio });
    }
  });

  // Close menus on outside click
  document.addEventListener("click", (e) => {
    if (!e.target.closest("#app-menu") && !e.target.closest("#btn-menu")) {
      if (!$("app-menu").classList.contains("hidden")) {
        $("app-menu").classList.add("hidden");
        closeAllMenus();
      }
    }
    if (!e.target.closest("#workspace-menu") && !e.target.closest("#btn-workspace")) {
      if (!$("workspace-menu").classList.contains("hidden")) {
        $("workspace-menu").classList.add("hidden");
        closeAllMenus();
      }
    }
    if (!e.target.closest("#tab-context-menu")) {
      if (!$("tab-context-menu").classList.contains("hidden")) {
        $("tab-context-menu").classList.add("hidden");
        closeAllMenus();
      }
    }
    if (!e.target.closest("#history-popup")) {
      if (!$("history-popup").classList.contains("hidden")) {
        $("history-popup").classList.add("hidden");
        closeAllMenus();
      }
    }
  });

  // Forward shortcuts typed inside chrome UI (with repeat guard)
  window.addEventListener("keydown", (e) => {
    if (e.repeat) return;
    if (e.key === "Escape") {
      closeModals();
      closeAllMenus();
      if (findBarOpen) closeFindBar();
      return;
    }
    const k = e.key;
    const low = k.length === 1 ? k.toLowerCase() : k;
    if (e.ctrlKey || e.metaKey || e.altKey || k === "F12" || k === "F11" || k === "F9") {
      if (
        ["t", "w", "n", "p", "a", "l", "r", "f", "d", "b", "h", "j", "k", "o", "s", "e", "m", "g", "c", "u", "1", "2", "3", "4", "5", "6", "7", "8", "9", ",", "+", "=", "-", "0", "Tab", "ArrowLeft", "ArrowRight", "Home", "F12", "F11", "F9", "i"].includes(low) ||
        ["ArrowLeft", "ArrowRight", "Home", "F12", "F11", "F9", "Tab"].includes(k)
      ) {
        const isEditable = e.target.tagName === "INPUT" || e.target.tagName === "TEXTAREA";
        if (!(isEditable && ["a", "c", "v", "x", "z"].includes(low) && !e.shiftKey && !e.altKey)) {
          e.preventDefault();
          send({
            cmd: "page_shortcut",
            ctrl: e.ctrlKey || e.metaKey,
            shift: e.shiftKey,
            alt: e.altKey,
            key: k,
          });
        }
      }
    }
  });

  // Receive Host Events from Rust
  window.__rpReceive = (msg) => {
    if (!msg || !msg.event) return;
    switch (msg.event) {
      case "state_sync":
        state = msg.state;
        applyTheme();
        renderTabs();
        renderToolbar();
        break;
      case "autocomplete_results":
        if (omniboxFocused && msg.query === $("omnibox-input").value) {
          acItems = msg.items || [];
          renderAutocomplete();
        }
        break;
      case "find_matches":
        $("find-count").textContent = msg.total > 0 ? `${msg.current} of ${msg.total}` : "0 of 0";
        break;
      case "open_quick_tab_search":
        openTabSearchModal();
        break;
      case "open_command_palette":
        openCommandPalette();
        break;
      case "notes_data":
        notesData = msg.notes || [];
        renderNotesList();
        break;
      case "open_find_bar":
        openFindBar();
        break;
      case "open_bookmark_popover":
        openBookmarkModal();
        break;
      case "open_modal":
        if (msg.modal_id === "modal-groups") openGroupsModal();
        else if (msg.modal_id) openModal(msg.modal_id);
        break;
      case "focus_omnibox":
        $("omnibox-input").focus();
        $("omnibox-input").select();
        break;
      case "panic_mode_changed":
        renderPanicOverlay(!!msg.active, msg.decoy_title, msg.decoy_mode);
        break;
      case "toast":
        showToast(msg.message);
        break;
    }
  };

  window.addEventListener("resize", () => {
    updateTabOverflowButtons();
    updateSplitDivider();
  });
  send({ cmd: "request_state_sync" });
})();
