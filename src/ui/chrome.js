(() => {
  const send = (payload) => {
    if (payload && (payload.cmd === "select_tab" || payload.cmd === "new_tab")) {
      closeAllChromeOverlays();
    }
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify(payload));
    }
  };

  let state = null;
  let acItems = [];
  let acSelected = -1;
  let omniboxFocused = false;
  let omniboxBlurTimer = null;
  let justFocused = false;
  let findBarOpen = false;
  let modalOpen = false;
  let dropdownHeight = 0;
  let rightOverlayWidth = 0;
  let dragTabId = null;
  let knownTabIds = new Set();
  let initialRenderDone = false;
  let lastActiveTabId = null;
  let lastTabRenderSig = "";
  let lastTabLayout = null;
  let lastBookmarksSig = "";
  let lastExtensionsSig = "";
  let lastMaximizedState = null;
  let lastReloadLoading = null;
  let lastSecMode = "";
  let lastStarred = null;
  let lastPanicSig = "";
  let notesData = [];
  let activeNoteId = null;
  let pendingSaveNoteTitle = null;
  let paletteItems = [];
  let paletteSelected = 0;
  let tabSearchItems = [];
  let tabSearchSelected = 0;
  let lastFocusedBeforeModal = null;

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
    closeXs: `<svg class="svg-icon xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>`,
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
    const themeCls = `theme-${state.theme || "dark"}`;
    document.documentElement.classList.remove("theme-dark", "theme-light", "theme-system");
    document.documentElement.classList.add(themeCls);
    document.documentElement.classList.toggle("is-private", !!state.is_private);
    document.body.classList.remove("theme-dark", "theme-light", "theme-system");
    document.body.classList.add(themeCls);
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

    if (state.is_fullscreen && findBarOpen) {
      findBarOpen = false;
      $("find-bar").classList.add("hidden");
      document.body.classList.remove("has-find-bar");
    }

    if (lastMaximizedState !== !!state.is_maximized) {
      lastMaximizedState = !!state.is_maximized;
      document.querySelectorAll(".max-icon").forEach((svg) => {
        svg.innerHTML = state.is_maximized ? SVG.winRestore : SVG.winMax;
      });
      document.querySelectorAll(".win-max").forEach((btn) => {
        btn.title = state.is_maximized ? "Restore" : "Maximize";
      });
    }

    $("private-pill").classList.toggle("hidden", !state.is_private);
    const goonEnabled = state.goon_corner_enabled !== false;
    const curTab = activeTab();
    const isGoonActive = curTab && curTab.url.startsWith("about:goon");
    $("btn-goon-corner-horiz").classList.toggle("hidden", !goonEnabled);
    $("btn-goon-corner-horiz").classList.toggle("active", !!isGoonActive);
    $("btn-goon-corner-vert").classList.toggle("hidden", !goonEnabled);
    $("btn-goon-corner-vert").classList.toggle("active", !!isGoonActive);
    $("btn-layout-toggle").classList.toggle("active", isVert);

    $("tab-bar-horizontal").classList.toggle("hidden", isVert);
    $("tab-sidebar-vertical").classList.toggle("hidden", !isVert);
    $("vert-window-controls").classList.toggle("hidden", !isVert);
    $("vert-drag-spacer").classList.toggle("hidden", !isVert);
    const clampedSidebarW = Math.max(160, Math.min(state.sidebar_width || 240, Math.floor(window.innerWidth * 0.45)));
    $("tab-sidebar-vertical").style.width = `${clampedSidebarW}px`;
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
      wsDot.style.background = sanitizeColor(ws.color);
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

  function getLayoutMetrics() {
    if (!state) return null;
    if (state.is_fullscreen) {
      return {
        leftX: 0,
        topY: 0,
        bottomPad: 0,
        contentW: Math.max(120, window.innerWidth),
      };
    }
    const isVert = state.tab_layout === "vertical";
    const compactHidden = !!state.compact_mode && !state.compact_reveal;
    const framePad = state.is_maximized ? 0 : 4;
    const sidebarW = Math.max(160, Math.min(state.sidebar_width || 240, Math.floor(window.innerWidth * 0.45)));
    const leftX = compactHidden ? framePad : (isVert ? sidebarW : framePad);
    const bookmarksH = state.show_bookmarks_bar ? 30 : 0;
    const findH = findBarOpen ? 42 : 0;
    const baseTopY = compactHidden ? 6 : (isVert ? 44 : 86) + bookmarksH;
    const topY = Math.min(window.innerHeight - 40, baseTopY + findH + dropdownHeight);
    const notesW = state.notes_panel_open ? 320 : 0;
    const rightReserve = Math.max(notesW, rightOverlayWidth);
    const contentW = Math.max(120, window.innerWidth - leftX - framePad - rightReserve);
    return { leftX, topY, bottomPad: framePad, contentW };
  }

  function updateSplitDivider() {
    const div = $("split-divider");
    if (!state || !state.split_tab_id || state.split_tab_id === state.active_tab_id) {
      div.classList.add("hidden");
      return;
    }
    const m = getLayoutMetrics();
    if (!m) return;
    const ratio = Math.max(0.25, Math.min(0.75, state.split_ratio || 0.5));
    const usableW = Math.max(120, m.contentW - 6);
    const x = m.leftX + Math.round(usableW * ratio);
    div.style.left = `${x}px`;
    div.style.top = `${m.topY}px`;
    div.style.bottom = `${m.bottomPad}px`;
    div.classList.remove("hidden");
  }

  function renderPanicOverlay(active, title, mode) {
    const sig = `${active ? 1 : 0}|${title}|${mode}`;
    if (sig === lastPanicSig) return;
    lastPanicSig = sig;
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

  function updateTabNode(el, tab, idx) {
    el._tabData = tab;
    el.classList.toggle("active", tab.id === state.active_tab_id);
    el.classList.toggle("pinned", !!tab.is_pinned);
    el.classList.toggle("sleeping", !!tab.is_sleeping);
    el.setAttribute("aria-selected", tab.id === state.active_tab_id ? "true" : "false");
    el.dataset.tabId = tab.id;
    el.dataset.tabIndex = String(idx);
    el.title = tab.title || tab.url;

    let iconWrap = el.querySelector(":scope > .tab-icon-wrap");
    if (!iconWrap) {
      iconWrap = document.createElement("div");
      iconWrap.className = "tab-icon-wrap";
      el.prepend(iconWrap);
    }
    const isLoading = !!(tab.is_loading && !tab.is_sleeping);
    const iconSig = isLoading
      ? "loading"
      : tab.favicon
        ? `fav:${tab.favicon}`
        : tab.url.startsWith("about:")
          ? "about"
          : "globe";
    if (iconWrap.dataset.iconSig !== iconSig) {
      iconWrap.dataset.iconSig = iconSig;
      iconWrap.innerHTML = "";
      if (isLoading) {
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
    }

    const showTitle = !tab.is_pinned || state.tab_layout === "vertical";
    let titleEl = el.querySelector(":scope > .tab-title");
    if (showTitle) {
      if (!titleEl) {
        titleEl = document.createElement("span");
        titleEl.className = "tab-title";
        iconWrap.after(titleEl);
      }
      const nextTitle = tab.title || tab.url || "New Tab";
      if (titleEl.textContent !== nextTitle) titleEl.textContent = nextTitle;
    } else if (titleEl) {
      titleEl.remove();
    }

    const showSplit = !!(state.split_tab_id && state.split_tab_id === tab.id);
    let sdot = el.querySelector(":scope > .tab-split-dot");
    if (showSplit) {
      if (!sdot) {
        sdot = document.createElement("span");
        sdot.className = "tab-split-dot";
        sdot.title = "Active in right Split View pane";
        el.appendChild(sdot);
      }
    } else if (sdot) {
      sdot.remove();
    }

    let sleepBadge = el.querySelector(':scope > [data-tab-role="sleep"]');
    if (tab.is_sleeping) {
      if (!sleepBadge) {
        sleepBadge = document.createElement("span");
        sleepBadge.className = "tab-badge-btn";
        sleepBadge.dataset.tabRole = "sleep";
        sleepBadge.innerHTML = SVG.moon;
        sleepBadge.title = "Sleeping tab (click to wake)";
        el.appendChild(sleepBadge);
      }
    } else if (sleepBadge) {
      sleepBadge.remove();
    }

    let muteBtn = el.querySelector(':scope > [data-tab-role="mute"]');
    if (tab.is_audio_playing || tab.is_muted) {
      if (!muteBtn) {
        muteBtn = document.createElement("button");
        muteBtn.dataset.tabRole = "mute";
        muteBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          send({ cmd: "toggle_mute_tab", tab_id: el._tabData.id });
        });
        el.appendChild(muteBtn);
      }
      muteBtn.className = "tab-badge-btn" + (tab.is_muted ? " muted" : "");
      const mutedStr = String(!!tab.is_muted);
      if (muteBtn.dataset.muted !== mutedStr) {
        muteBtn.dataset.muted = mutedStr;
        muteBtn.innerHTML = tab.is_muted ? SVG.volMute : SVG.volOn;
      }
      muteBtn.title = tab.is_muted ? "Unmute tab" : "Mute tab";
    } else if (muteBtn) {
      muteBtn.remove();
    }

    let closeBtn = el.querySelector(":scope > .tab-close");
    if (!tab.is_pinned) {
      if (!closeBtn) {
        closeBtn = document.createElement("button");
        closeBtn.className = "tab-close";
        closeBtn.innerHTML = SVG.closeXs;
        closeBtn.title = "Close Tab (Ctrl+W)";
        closeBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          send({ cmd: "close_tab", tab_id: el._tabData.id });
        });
        el.appendChild(closeBtn);
      }
    } else if (closeBtn) {
      closeBtn.remove();
    }

    const grp = groupFor(tab.group_id);
    const barColor = grp
      ? sanitizeColor(grp.color)
      : tab.group_id === "goon_corner"
        ? "#c084fc"
        : "";
    let bar = el.querySelector(":scope > .tab-group-bar");
    if (barColor) {
      if (!bar) {
        bar = document.createElement("div");
        bar.className = "tab-group-bar";
        el.appendChild(bar);
      }
      if (bar.style.background !== barColor) bar.style.background = barColor;
    } else if (bar) {
      bar.remove();
    }
  }

  function createTabNode(tab, idx, isNew) {
    const el = document.createElement("div");
    el.className = "tab-item" + (isNew ? " tab-enter" : "");
    el.draggable = true;
    el.tabIndex = 0;
    el.setAttribute("role", "tab");
    updateTabNode(el, tab, idx);

    el.addEventListener("mousedown", (e) => {
      if (e.button === 0 && !e.target.closest("button")) {
        send({ cmd: "select_tab", tab_id: el._tabData.id });
      } else if (e.button === 1) {
        e.preventDefault();
      }
    });
    el.addEventListener("click", (e) => {
      if (e.target.closest("button")) return;
      if (e.detail === 0) {
        send({ cmd: "select_tab", tab_id: el._tabData.id });
      }
    });
    el.addEventListener("keydown", (e) => {
      if (e.target !== el) return;
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        send({ cmd: "select_tab", tab_id: el._tabData.id });
      }
    });
    el.addEventListener("auxclick", (e) => {
      if (e.button === 1) {
        e.preventDefault();
        e.stopPropagation();
        send({ cmd: "close_tab", tab_id: el._tabData.id });
      }
    });
    el.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      openTabContextMenu(e.clientX, e.clientY, el._tabData);
    });

    el.addEventListener("dragstart", (e) => {
      dragTabId = el._tabData.id;
      e.dataTransfer.effectAllowed = "move";
    });
    el.addEventListener("dragover", (e) => {
      e.preventDefault();
      el.classList.add("drag-over");
    });
    el.addEventListener("dragleave", (e) => {
      if (!e.relatedTarget || !el.contains(e.relatedTarget)) {
        el.classList.remove("drag-over");
      }
    });
    el.addEventListener("drop", (e) => {
      e.preventDefault();
      el.classList.remove("drag-over");
      const targetIdx = Number(el.dataset.tabIndex);
      if (dragTabId && dragTabId !== el._tabData.id && Number.isFinite(targetIdx)) {
        send({ cmd: "reorder_tab", tab_id: dragTabId, to_index: targetIdx });
      }
      dragTabId = null;
    });
    el.addEventListener("dragend", () => {
      dragTabId = null;
      document.querySelectorAll(".tab-item.drag-over").forEach((n) => n.classList.remove("drag-over"));
    });

    return el;
  }

  function reconcileChildren(container, desiredNodes) {
    desiredNodes.forEach((node, i) => {
      const cur = container.children[i];
      if (cur !== node) {
        container.insertBefore(node, cur || null);
      }
    });
    while (container.children.length > desiredNodes.length) {
      container.lastElementChild.remove();
    }
  }

  function renderTabs() {
    if (!state) return;
    const tabSig = JSON.stringify([
      state.tab_layout,
      state.active_workspace,
      state.active_tab_id,
      state.split_tab_id,
      state.tabs,
      state.groups,
    ]);
    if (tabSig === lastTabRenderSig) return;
    lastTabRenderSig = tabSig;

    const horiz = $("tabs-scroll-container");
    const vert = $("tabs-vertical-container");
    const prevScroll = horiz.scrollLeft;

    if (lastTabLayout !== state.tab_layout) {
      horiz.innerHTML = "";
      vert.innerHTML = "";
      lastTabLayout = state.tab_layout;
    }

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
      const existing = new Map();
      for (const child of Array.from(horiz.children)) {
        if (child.dataset && child.dataset.tabId) existing.set(child.dataset.tabId, child);
      }
      const desired = [];
      let activeNode = null;
      visibleTabs.forEach(({ tab, idx }) => {
        const isNew = initialRenderDone && !knownTabIds.has(tab.id);
        nextKnown.add(tab.id);
        let node = existing.get(tab.id);
        if (node) {
          updateTabNode(node, tab, idx);
          existing.delete(tab.id);
        } else {
          node = createTabNode(tab, idx, isNew);
        }
        if (tab.id === state.active_tab_id) activeNode = node;
        desired.push(node);
      });
      for (const stale of existing.values()) stale.remove();
      reconcileChildren(horiz, desired);
      horiz.scrollLeft = prevScroll;
      if (activeNode && state.active_tab_id !== lastActiveTabId) {
        activeNode.scrollIntoView({ block: "nearest", inline: "nearest" });
      }
      lastActiveTabId = state.active_tab_id;
      requestAnimationFrame(updateTabOverflowButtons);
    } else {
      const existingTabs = new Map();
      const existingHeaders = new Map();
      for (const child of Array.from(vert.children)) {
        if (child.dataset && child.dataset.tabId) {
          existingTabs.set(child.dataset.tabId, child);
        } else if (child.dataset && child.dataset.groupHeaderId) {
          existingHeaders.set(child.dataset.groupHeaderId, child);
        }
      }

      const getOrUpdateTab = (tab, idx) => {
        const isNew = initialRenderDone && !knownTabIds.has(tab.id);
        let node = existingTabs.get(tab.id);
        if (node) {
          updateTabNode(node, tab, idx);
          existingTabs.delete(tab.id);
        } else {
          node = createTabNode(tab, idx, isNew);
        }
        return node;
      };

      const getOrUpdateHeader = (id, color, label) => {
        let hdr = existingHeaders.get(id);
        if (hdr) {
          existingHeaders.delete(id);
        } else {
          hdr = document.createElement("div");
          hdr.className = "vert-group-header";
          hdr.dataset.groupHeaderId = id;
        }
        const sig = `${color}|${label}`;
        if (hdr.dataset.hdrSig !== sig) {
          hdr.dataset.hdrSig = sig;
          hdr.innerHTML = `<span class="vert-group-dot" style="background:${color}"></span><span>${escapeHtml(label)}</span>`;
        }
        return hdr;
      };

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

      const desired = [];
      ungrouped.forEach(({ tab, idx }) => {
        desired.push(getOrUpdateTab(tab, idx));
      });
      for (const grp of state.groups) {
        const items = grouped.get(grp.id);
        if (!items || items.length === 0) continue;
        desired.push(getOrUpdateHeader(grp.id, sanitizeColor(grp.color), `${grp.name} (${items.length})`));
        items.forEach(({ tab, idx }) => desired.push(getOrUpdateTab(tab, idx)));
      }
      const goonItems = grouped.get("goon_corner");
      if (goonItems && goonItems.length > 0) {
        desired.push(getOrUpdateHeader("goon_corner", "#c084fc", `Goon Corner (${goonItems.length})`));
        goonItems.forEach(({ tab, idx }) => desired.push(getOrUpdateTab(tab, idx)));
      }
      for (const stale of existingTabs.values()) stale.remove();
      for (const stale of existingHeaders.values()) stale.remove();
      reconcileChildren(vert, desired);
    }
    knownTabIds = nextKnown;
    initialRenderDone = true;
  }

  function updateTabOverflowButtons() {
    const c = $("tabs-scroll-container");
    const overflow = c.scrollWidth > c.clientWidth + 4;
    const leftBtn = $("tab-scroll-left");
    const rightBtn = $("tab-scroll-right");
    leftBtn.classList.toggle("hidden", !overflow);
    rightBtn.classList.toggle("hidden", !overflow);
    if (overflow) {
      leftBtn.disabled = c.scrollLeft <= 1;
      rightBtn.disabled = c.scrollLeft + c.clientWidth >= c.scrollWidth - 1;
    }
  }

  function renderToolbar() {
    const tab = activeTab();
    if (!tab) return;

    $("btn-back").disabled = !tab.can_go_back;
    $("btn-forward").disabled = !tab.can_go_forward;
    const loading = !!(tab.is_loading && !tab.is_sleeping);
    if (lastReloadLoading !== loading) {
      lastReloadLoading = loading;
      $("btn-reload").innerHTML = loading ? SVG.stop : SVG.reload;
      $("btn-reload").title = loading ? "Stop (Esc)" : "Reload (Ctrl+R)";
    }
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
    const secMode = (tab.url.startsWith("about:") || tab.url.startsWith("rustplorer://"))
      ? "about"
      : tab.mixed_content
        ? "mixed"
        : tab.is_https
          ? "https"
          : "http";
    if (lastSecMode !== secMode) {
      lastSecMode = secMode;
      secBtn.classList.remove("secure", "insecure");
      if (secMode === "about") {
        secBtn.innerHTML = SVG.compass;
      } else if (secMode === "mixed") {
        secBtn.innerHTML = SVG.warn;
        secBtn.classList.add("insecure");
      } else if (secMode === "https") {
        secBtn.innerHTML = SVG.lock;
        secBtn.classList.add("secure");
      } else {
        secBtn.innerHTML = SVG.unlock;
        secBtn.classList.add("insecure");
      }
    }

    const zoomPct = Math.round((tab.zoom_level || 1) * 100);
    $("btn-zoom-pill").textContent = `${zoomPct}%`;
    $("btn-zoom-pill").classList.toggle("hidden", zoomPct === 100);

    $("btn-reader").classList.toggle("active", !!tab.is_reader_mode);
    $("btn-split-view").classList.toggle("active", !!(state.split_tab_id && state.split_tab_id !== state.active_tab_id));
    $("btn-force-dark").classList.toggle("active", !!state.active_force_dark);
    $("btn-notes").classList.toggle("active", !!state.notes_panel_open);
    const starBtn = $("btn-bookmark-star");
    const isStarred = !!state.active_is_bookmarked;
    if (lastStarred !== isStarred) {
      const transitionedToStarred = lastStarred === false && isStarred;
      lastStarred = isStarred;
      starBtn.innerHTML = isStarred ? SVG.starFilled : SVG.starOutline;
      starBtn.classList.toggle("starred", isStarred);
      if (transitionedToStarred) {
        starBtn.classList.remove("star-pop");
        void starBtn.offsetWidth;
        starBtn.classList.add("star-pop");
      }
    }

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

    // Bookmarks Toolbar (only rebuild when items change)
    const bmSig = JSON.stringify(state.toolbar_bookmarks || []);
    if (bmSig !== lastBookmarksSig) {
      lastBookmarksSig = bmSig;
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

    const extList = $("extensions-list");
    if (extList) {
      const exts = state.extensions || [];
      const extSig = JSON.stringify(exts);
      if (extSig !== lastExtensionsSig) {
        lastExtensionsSig = extSig;
        extList.textContent = "";
        exts.forEach((ext) => {
          const btn = document.createElement("button");
          btn.className = "ext-btn";
          btn.title = ext.title || ext.name || ext.id;
          btn.setAttribute("aria-label", ext.title || ext.name || ext.id);
          if (ext.icon_url) {
            const img = document.createElement("img");
            img.src = ext.icon_url;
            img.alt = "";
            btn.appendChild(img);
          } else {
            const mono = document.createElement("span");
            mono.className = "ext-btn-mono";
            mono.textContent = (ext.name || ext.id || "E").trim().charAt(0) || "E";
            btn.appendChild(mono);
          }
          btn.addEventListener("click", () => {
            closeOmniboxDropdown();
            if (ext.has_popup) {
              const r = btn.getBoundingClientRect();
              send({ cmd: "open_extension_popup", ext_id: ext.id, x: Math.round(r.left), y: Math.round(r.bottom + 4) });
            } else if (ext.has_options) {
              send({ cmd: "open_extension_options", ext_id: ext.id });
            } else {
              send({ cmd: "new_tab", url: "about:addons", group_id: null, active: true });
            }
          });
          extList.appendChild(btn);
        });
      }
    }
  }

  function positionOmniboxDropdown() {
    $("omnibox-dropdown").classList.add("hidden");
    if (dropdownHeight !== 0) {
      dropdownHeight = 0;
      syncOverlay();
    }
    if (!omniboxFocused || acItems.length === 0) return;
    const box = $("omnibox-wrap").getBoundingClientRect();
    send({
      cmd: "update_omnibox_popup",
      x: Math.round(box.left),
      y: Math.round(box.bottom + 4),
      width: Math.round(box.width),
      items: acItems,
      selected: acSelected,
    });
  }

  window.__rpBlurOmnibox = () => {
    if (omniboxBlurTimer) {
      clearTimeout(omniboxBlurTimer);
      omniboxBlurTimer = null;
    }
    omniboxFocused = false;
    justFocused = false;
    acItems = [];
    acSelected = -1;
    $("omnibox-dropdown").classList.add("hidden");
    if (dropdownHeight !== 0) {
      dropdownHeight = 0;
      syncOverlay();
    }
    send({ cmd: "close_omnibox_popup" });
    const input = $("omnibox-input");
    if (input) input.blur();
    renderToolbar();
  };

  window.__rpSetOmniboxText = (text) => {
    if (omniboxBlurTimer) {
      clearTimeout(omniboxBlurTimer);
      omniboxBlurTimer = null;
    }
    const val = typeof text === "string" ? text : "";
    const input = $("omnibox-input");
    if (!input) return;
    input.value = val;
    omniboxFocused = true;
    acSelected = -1;
    input.focus();
    justFocused = false;
    input.setSelectionRange(val.length, val.length);
    send({ cmd: "omnibox_query", query: val });
  };

  function renderAutocomplete() {
    const dd = $("omnibox-dropdown");
    dd.classList.add("hidden");
    if (dropdownHeight !== 0) {
      dropdownHeight = 0;
      syncOverlay();
    }
    if (!omniboxFocused || acItems.length === 0) {
      send({ cmd: "close_omnibox_popup" });
      return;
    }
    positionOmniboxDropdown();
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

  function closeAllChromeOverlays() {
    acItems = [];
    acSelected = -1;
    dropdownHeight = 0;
    rightOverlayWidth = 0;
    modalOpen = false;
    lastFocusedBeforeModal = null;
    [
      "omnibox-dropdown",
      "modal-tab-search",
      "modal-command-palette",
      "modal-bookmark",
      "modal-clear-data",
      "modal-groups",
      "modal-shield",
      "modal-ram",
      "app-menu",
      "tab-context-menu",
      "history-popup",
      "workspace-menu",
      "modal-backdrop",
    ].forEach((id) => {
      const el = $(id);
      if (el) el.classList.add("hidden");
    });
    document.querySelectorAll(".modal-card").forEach((c) => c.classList.add("hidden"));
    send({ cmd: "close_omnibox_popup" });
    syncOverlay();
  }

  function closeOmniboxDropdown() {
    acItems = [];
    acSelected = -1;
    $("omnibox-dropdown").classList.add("hidden");
    if (dropdownHeight !== 0) {
      dropdownHeight = 0;
      syncOverlay();
    }
    send({ cmd: "close_omnibox_popup" });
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
    if (!modalOpen && document.activeElement instanceof HTMLElement) {
      lastFocusedBeforeModal = document.activeElement;
    }
    document.querySelectorAll(".modal-card").forEach((c) => c.classList.add("hidden"));
    const card = $(cardId);
    card.classList.remove("hidden");
    $("modal-backdrop").classList.remove("hidden");
    modalOpen = true;
    syncOverlay();
    const autoTarget = card.querySelector("input, select, button.primary, .modal-close");
    if (autoTarget) autoTarget.focus();
  }

  function closeModals() {
    if (!modalOpen && $("modal-backdrop").classList.contains("hidden")) return;
    $("modal-backdrop").classList.add("hidden");
    document.querySelectorAll(".modal-card").forEach((c) => c.classList.add("hidden"));
    modalOpen = false;
    syncOverlay();
    if (lastFocusedBeforeModal && document.contains(lastFocusedBeforeModal)) {
      lastFocusedBeforeModal.focus();
    }
    lastFocusedBeforeModal = null;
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
    const items = [
      {
        label: tab.is_pinned ? "Unpin Tab" : "Pin Tab",
        payload: { cmd: "toggle_pin_tab", tab_id: tab.id },
      },
      {
        label: "Duplicate Tab",
        payload: { cmd: "duplicate_tab", tab_id: tab.id },
      },
      {
        label: tab.is_muted ? "Unmute Tab" : "Mute Tab",
        payload: { cmd: "toggle_mute_tab", tab_id: tab.id },
      },
    ];
    if (state.active_tab_id !== tab.id) {
      items.push({
        label:
          state.split_tab_id === tab.id
            ? "Close from Split View"
            : "Open in Split View (Side-by-Side)",
        payload:
          state.split_tab_id === tab.id
            ? { cmd: "close_split_view" }
            : { cmd: "toggle_split_view", partner_tab_id: tab.id },
      });
      items.push({
        label: "Put Tab to Sleep (Free RAM)",
        payload: { cmd: "sleep_tab", tab_id: tab.id },
      });
    } else if (state.split_tab_id) {
      items.push({
        label: "Swap Split View Panes",
        payload: { cmd: "swap_split_panes" },
      });
      items.push({
        label: "Close Split View",
        payload: { cmd: "close_split_view" },
      });
    }
    items.push({ separator: true });
    items.push({
      label: "Remove from Group",
      payload: { cmd: "assign_tab_group", tab_id: tab.id, group_id: null },
    });
    (state.groups || []).forEach((g) => {
      items.push({
        label: `Move to "${g.name}"`,
        color: sanitizeColor(g.color),
        payload: { cmd: "assign_tab_group", tab_id: tab.id, group_id: g.id },
      });
    });
    items.push({
      label: 'Move to "Goon Corner"',
      color: "#c084fc",
      payload: { cmd: "assign_tab_group", tab_id: tab.id, group_id: "goon_corner" },
    });
    items.push({ separator: true });
    items.push({
      label: "Close Tab",
      kbd: "Ctrl+W",
      danger: true,
      payload: { cmd: "close_tab", tab_id: tab.id },
    });
    $("tab-context-menu")?.classList.add("hidden");
    send({ cmd: "open_floating_menu", x, y, width: 250, items });
  }

  function openHistoryPopup(btnEl, forward) {
    if (!state || !state.active_history_stack) return;
    const stack = state.active_history_stack;
    const cur = state.active_history_index || 0;
    const entries = [];
    if (forward) {
      for (let i = cur + 1; i < stack.length; i++) entries.push({ i, entry: stack[i] });
    } else {
      for (let i = cur - 1; i >= 0; i--) entries.push({ i, entry: stack[i] });
    }
    if (entries.length === 0) return;

    const items = entries.map(({ i, entry }) => ({
      label: entry.title || entry.url,
      payload: { cmd: "jump_history", index: i },
    }));
    const rect = btnEl.getBoundingClientRect();
    $("history-popup")?.classList.add("hidden");
    send({
      cmd: "open_floating_menu",
      x: rect.left,
      y: rect.bottom + 4,
      width: 280,
      items,
    });
  }

  function openBookmarkModal() {
    const tab = activeTab();
    if (!tab) return;
    const isBm = !!state?.active_is_bookmarked;
    const existing = (state?.toolbar_bookmarks || []).find((b) => b.url === tab.url);
    $("bm-modal-title").textContent = isBm ? "Edit Bookmark" : "Add Bookmark";
    $("bm-title").value = existing?.title || tab.title || tab.url;
    if (existing?.folder && Array.from($("bm-folder").options).some((o) => o.value === existing.folder)) {
      $("bm-folder").value = existing.folder;
    }
    $("bm-tags").value = existing?.tags || "";
    $("bm-remove").classList.toggle("hidden", !isBm);
    openModal("modal-bookmark");
    $("bm-title").focus();
    $("bm-title").select();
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
    tabSearchSelected = 0;
    openModal("modal-tab-search");
    const input = $("tab-search-input");
    input.value = "";
    renderTabSearchList("");
    input.focus();
  }

  function openWorkspaceMenu(anchorEl) {
    const items = [
      {
        label: "All Spaces",
        color: "var(--rp-accent)",
        kbd: (state?.active_workspace || null) === null ? "Active" : "",
        payload: { cmd: "switch_workspace", workspace_id: null },
      },
      ...(state?.groups || []).map((g) => ({
        label: g.name,
        color: sanitizeColor(g.color),
        kbd: (state?.active_workspace || null) === g.id ? "Active" : "",
        payload: { cmd: "switch_workspace", workspace_id: g.id },
      })),
      {
        label: "Goon Corner",
        color: "#c084fc",
        kbd: (state?.active_workspace || null) === "goon_corner" ? "Active" : "",
        payload: { cmd: "switch_workspace", workspace_id: "goon_corner" },
      },
    ];
    const rect = anchorEl.getBoundingClientRect();
    $("workspace-menu")?.classList.add("hidden");
    send({
      cmd: "open_floating_menu",
      x: rect.left,
      y: rect.bottom + 4,
      width: 220,
      items,
    });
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
      { kind: "Command", title: "Privacy Check & DNS (about:privacy)", kbd: "", fn: () => send({ cmd: "new_tab", url: "about:privacy", group_id: null, active: true }) },
      { kind: "Command", title: "Add-ons & Extensions (about:addons)", kbd: "", fn: () => send({ cmd: "new_tab", url: "about:addons", group_id: null, active: true }) },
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
    const selRow = list.querySelector(".ac-row.selected");
    if (selRow) selRow.scrollIntoView({ block: "nearest" });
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
    if (notesData.length === 0) {
      list.innerHTML = `<div class="notes-empty">No notes yet. Click + or Clip URL to create one.</div>`;
      return;
    }
    notesData.forEach((n) => {
      const el = document.createElement("div");
      el.className = "note-item" + (n.id === activeNoteId ? " active" : "");
      el.tabIndex = 0;
      el.innerHTML = `
        <div class="note-item-title">${escapeHtml(n.title)}</div>
        <div class="note-item-preview">${escapeHtml((n.content || n.source_url || "").replace(/\s+/g, " ").slice(0, 60))}</div>
      `;
      const openNote = () => {
        activeNoteId = n.id;
        $("note-title").value = n.title;
        $("note-content").value = n.content;
        $("btn-note-delete").classList.remove("hidden");
        renderNotesList();
      };
      el.addEventListener("click", openNote);
      el.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          openNote();
        }
      });
      list.appendChild(el);
    });
  }

  function renderTabSearchList(q) {
    const list = $("tab-search-list");
    list.innerHTML = "";
    const needle = q.trim().toLowerCase();
    tabSearchItems = (state?.tabs || []).filter(
      (t) =>
        !needle ||
        (t.title || "").toLowerCase().includes(needle) ||
        (t.url || "").toLowerCase().includes(needle)
    );
    if (tabSearchSelected >= tabSearchItems.length) tabSearchSelected = 0;
    tabSearchItems.forEach((t, i) => {
      const row = document.createElement("div");
      row.className = "ac-row" + (i === tabSearchSelected ? " selected" : "");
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
    const selRow = list.querySelector(".ac-row.selected");
    if (selRow) selRow.scrollIntoView({ block: "nearest" });
  }

  function openGroupsModal() {
    const list = $("groups-list");
    list.innerHTML = "";
    (state?.groups || []).forEach((g) => {
      const row = document.createElement("div");
      row.className = "group-row";
      row.innerHTML = `<span style="display:flex;align-items:center;gap:8px;"><span class="vert-group-dot" style="background:${sanitizeColor(g.color)}"></span>${escapeHtml(g.name)}</span><span style="color:var(--text-muted);font-size:11px;">Container: ${escapeHtml(g.id)}</span>`;
      list.appendChild(row);
    });
    openModal("modal-groups");
  }

  function openFindBar() {
    findBarOpen = true;
    $("find-bar").classList.remove("hidden");
    document.body.classList.add("has-find-bar");
    updateSplitDivider();
    syncOverlay();
    $("find-input").focus();
    $("find-input").select();
  }

  function closeFindBar() {
    findBarOpen = false;
    $("find-bar").classList.add("hidden");
    document.body.classList.remove("has-find-bar");
    updateSplitDivider();
    syncOverlay();
    send({ cmd: "close_find_bar" });
  }

  function escapeHtml(s) {
    return String(s ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function sanitizeColor(c) {
    const val = String(c ?? "").trim();
    if (
      /^#[0-9a-fA-F]{3,8}$/.test(val) ||
      /^var\(--[a-zA-Z0-9_-]+\)$/.test(val) ||
      /^[a-zA-Z]{1,24}$/.test(val)
    ) {
      return val;
    }
    return "var(--rp-accent)";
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
  tabsScroll.addEventListener("scroll", updateTabOverflowButtons);
  $("tab-scroll-left").addEventListener("click", () => {
    tabsScroll.scrollBy({ left: -200, behavior: "smooth" });
  });
  $("tab-scroll-right").addEventListener("click", () => {
    tabsScroll.scrollBy({ left: 200, behavior: "smooth" });
  });

  $("btn-back").addEventListener("click", () => {
    closeOmniboxDropdown();
    send({ cmd: "go_back" });
  });
  $("btn-forward").addEventListener("click", () => {
    closeOmniboxDropdown();
    send({ cmd: "go_forward" });
  });
  $("btn-back").addEventListener("contextmenu", (e) => {
    e.preventDefault();
    closeOmniboxDropdown();
    openHistoryPopup($("btn-back"), false);
  });
  $("btn-forward").addEventListener("contextmenu", (e) => {
    e.preventDefault();
    closeOmniboxDropdown();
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
    if (omniboxBlurTimer) {
      clearTimeout(omniboxBlurTimer);
      omniboxBlurTimer = null;
    }
    omniboxFocused = true;
    justFocused = true;
    omnibox.select();
    send({ cmd: "omnibox_query", query: omnibox.value });
  });
  omnibox.addEventListener("mouseup", (e) => {
    if (justFocused) {
      justFocused = false;
      e.preventDefault();
    }
  });
  omnibox.addEventListener("blur", () => {
    if (omniboxBlurTimer) clearTimeout(omniboxBlurTimer);
    omniboxBlurTimer = setTimeout(() => {
      omniboxBlurTimer = null;
      omniboxFocused = false;
      justFocused = false;
      closeOmniboxDropdown();
      renderToolbar();
    }, 35);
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
        const val = omnibox.value.trim();
        if (!val) return;
        closeOmniboxDropdown();
        send({ cmd: "navigate", url: omnibox.value });
        omnibox.blur();
      }
    } else if (e.key === "Escape") {
      e.preventDefault();
      const tab = activeTab();
      omnibox.value = !tab || tab.url === "about:newtab" ? "" : tab.url;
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
  if ($("btn-addons")) {
    $("btn-addons").addEventListener("click", () => {
      closeOmniboxDropdown();
      send({ cmd: "new_tab", url: "about:addons", group_id: null, active: true });
    });
  }
  if ($("extensions-list")) {
    $("extensions-list").addEventListener("click", () => closeOmniboxDropdown());
  }
  $("btn-tab-search").addEventListener("click", openTabSearchModal);
  $("btn-layout-toggle").addEventListener("click", () => send({ cmd: "toggle_tab_layout" }));
  $("btn-manage-groups").addEventListener("click", openGroupsModal);
  $("btn-workspace").addEventListener("click", (e) => {
    e.stopPropagation();
    closeOmniboxDropdown();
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
  $("bookmarks-bar").addEventListener("mouseleave", armCompactHide);
  $("tab-sidebar-vertical").addEventListener("mouseleave", armCompactHide);
  $("tab-bar-horizontal").addEventListener("mouseenter", () => clearTimeout(compactHideTimer));
  $("nav-toolbar").addEventListener("mouseenter", () => clearTimeout(compactHideTimer));
  $("bookmarks-bar").addEventListener("mouseenter", () => clearTimeout(compactHideTimer));
  $("tab-sidebar-vertical").addEventListener("mouseenter", () => clearTimeout(compactHideTimer));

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
  const saveCurrentNote = () => {
    const t = activeTab();
    const title = $("note-title").value.trim() || "Quick Note";
    if (activeNoteId == null) pendingSaveNoteTitle = title;
    send({
      cmd: "upsert_note",
      id: activeNoteId,
      title,
      content: $("note-content").value,
      source_url: t ? t.url : "",
    });
  };
  $("btn-note-save").addEventListener("click", saveCurrentNote);
  $("note-title").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      saveCurrentNote();
    }
  });
  $("note-content").addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      saveCurrentNote();
    }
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
    closeOmniboxDropdown();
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

  $("tab-search-input").addEventListener("input", (e) => {
    tabSearchSelected = 0;
    renderTabSearchList(e.target.value);
  });
  $("tab-search-input").addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" && tabSearchItems.length > 0) {
      e.preventDefault();
      tabSearchSelected = (tabSearchSelected + 1) % tabSearchItems.length;
      renderTabSearchList($("tab-search-input").value);
    } else if (e.key === "ArrowUp" && tabSearchItems.length > 0) {
      e.preventDefault();
      tabSearchSelected = (tabSearchSelected - 1 + tabSearchItems.length) % tabSearchItems.length;
      renderTabSearchList($("tab-search-input").value);
    } else if (e.key === "Enter" && tabSearchItems[tabSearchSelected]) {
      e.preventDefault();
      const targetTab = tabSearchItems[tabSearchSelected];
      closeModals();
      send({ cmd: "select_tab", tab_id: targetTab.id });
    }
  });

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

  const saveBookmarkForm = () => {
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
  };
  $("bm-save").addEventListener("click", saveBookmarkForm);
  [$("bm-title"), $("bm-tags")].forEach((inp) => {
    inp.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        saveBookmarkForm();
      }
    });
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
  $("btn-open-privacy-check").addEventListener("click", () => {
    send({ cmd: "new_tab", url: "about:privacy", group_id: null, active: true });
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

  const addGroupFromForm = () => {
    const name = $("new-group-name").value.trim();
    if (!name) return;
    const slug = name.toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_+|_+$/g, "");
    const id = slug || `group_${Date.now()}`;
    send({ cmd: "upsert_group", id, name, color: $("new-group-color").value });
    $("new-group-name").value = "";
    closeModals();
  };
  $("btn-add-group").addEventListener("click", addGroupFromForm);
  $("new-group-name").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      addGroupFromForm();
    }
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
      const maxW = Math.max(160, Math.min(440, Math.floor(window.innerWidth * 0.45)));
      const w = Math.max(160, Math.min(maxW, e.clientX));
      $("tab-sidebar-vertical").style.width = `${w}px`;
    } else if (resizingSplit) {
      const m = getLayoutMetrics();
      if (!m) return;
      const ratio = Math.max(0.25, Math.min(0.75, (e.clientX - m.leftX) / m.contentW));
      const usableW = Math.max(120, m.contentW - 6);
      $("split-divider").style.left = `${m.leftX + Math.round(usableW * ratio)}px`;
    }
  });
  window.addEventListener("mouseup", (e) => {
    if (resizingSidebar) {
      resizingSidebar = false;
      const maxW = Math.max(160, Math.min(440, Math.floor(window.innerWidth * 0.45)));
      const w = Math.max(160, Math.min(maxW, e.clientX));
      send({ cmd: "set_sidebar_width", width: Math.round(w) });
    }
    if (resizingSplit) {
      resizingSplit = false;
      $("split-divider").classList.remove("dragging");
      const m = getLayoutMetrics();
      if (!m) return;
      const ratio = Math.max(0.25, Math.min(0.75, (e.clientX - m.leftX) / m.contentW));
      send({ cmd: "set_split_ratio", ratio });
    }
  });

  // Close omnibox popup immediately on any mousedown outside #omnibox-wrap
  document.addEventListener("mousedown", (e) => {
    if (!e.target.closest("#omnibox-wrap")) {
      if (omniboxFocused || acItems.length > 0 || !$("omnibox-dropdown").classList.contains("hidden")) {
        closeOmniboxDropdown();
      }
    }
  });

  window.addEventListener("blur", () => {
    if (omniboxFocused || acItems.length > 0) {
      window.__rpBlurOmnibox();
    }
  });

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      window.__rpBlurOmnibox();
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

  // Forward shortcuts typed inside chrome UI (with repeat and AltGr guards)
  window.addEventListener("keydown", (e) => {
    if (e.repeat) return;
    if (e.getModifierState && e.getModifierState("AltGraph")) return;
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
        if (document.hasFocus() && omniboxFocused && document.activeElement === $("omnibox-input") && msg.query === $("omnibox-input").value) {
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
        if (pendingSaveNoteTitle && activeNoteId == null) {
          const match = notesData.find((n) => n.title === pendingSaveNoteTitle);
          if (match) {
            activeNoteId = match.id;
            $("btn-note-delete").classList.remove("hidden");
          }
          pendingSaveNoteTitle = null;
        }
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
        closeModals();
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
    if (state) {
      const clampedSidebarW = Math.max(160, Math.min(state.sidebar_width || 240, Math.floor(window.innerWidth * 0.45)));
      $("tab-sidebar-vertical").style.width = `${clampedSidebarW}px`;
    }
    closeOmniboxDropdown();
    updateSplitDivider();
  });
  send({ cmd: "request_state_sync" });
})();
