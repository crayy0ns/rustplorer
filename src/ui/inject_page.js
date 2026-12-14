(() => {
  if (window.__rpInjected) return;
  window.__rpInjected = true;

  const TAB_ID = window.__RP_TAB_ID || "";
  const isTopFrame = (() => {
    try {
      return window.self === window.top;
    } catch (_) {
      return false;
    }
  })();

  const post = (payload) => {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify(payload));
    }
  };

  // 0. Privacy & Anti-Fingerprinting Content Hooks
  if (window.__RP_GPC_DNT) {
    try {
      Object.defineProperty(navigator, "globalPrivacyControl", {
        get: () => true,
        configurable: true,
      });
    } catch (_) {}
    try {
      Object.defineProperty(navigator, "doNotTrack", {
        get: () => "1",
        configurable: true,
      });
    } catch (_) {}
  }

  if (window.__RP_WEBRTC_GUARD) {
    const isPrivateHostCandidate = (cand) => {
      if (!cand || typeof cand !== "string") return false;
      const s = cand.toLowerCase();
      if (!s.includes("typ host")) return false;
      return (
        /\b10\.\d{1,3}\.\d{1,3}\.\d{1,3}\b/.test(s) ||
        /\b192\.168\.\d{1,3}\.\d{1,3}\b/.test(s) ||
        /\b172\.(1[6-9]|2\d|3[0-1])\.\d{1,3}\.\d{1,3}\b/.test(s) ||
        /\b169\.254\.\d{1,3}\.\d{1,3}\b/.test(s) ||
        /\bfe80:[0-9a-f:]*\b/i.test(s) ||
        /[a-z0-9-]+\.local\b/i.test(s)
      );
    };

    const filterSdpCandidates = (sdp) => {
      if (!sdp || typeof sdp !== "string") return sdp;
      return sdp
        .split(/\r?\n/)
        .filter((line) => !(line.startsWith("a=candidate:") && isPrivateHostCandidate(line)))
        .join("\r\n");
    };

    const filterDesc = (desc) => {
      if (!desc || !desc.sdp) return desc;
      const filtered = filterSdpCandidates(desc.sdp);
      if (filtered === desc.sdp) return desc;
      try {
        return new RTCSessionDescription({ type: desc.type, sdp: filtered });
      } catch (_) {
        return { type: desc.type, sdp: filtered };
      }
    };

    const wrapSdpDescGetter = (proto, propName) => {
      try {
        const origDesc = Object.getOwnPropertyDescriptor(proto, propName);
        if (origDesc && origDesc.get) {
          Object.defineProperty(proto, propName, {
            configurable: true,
            get() {
              return filterDesc(origDesc.get.call(this));
            },
          });
        }
      } catch (_) {}
    };

    const wrapSdpMethod = (proto, methodName) => {
      try {
        const orig = proto[methodName];
        if (typeof orig !== "function") return;
        proto[methodName] = function () {
          const args = Array.from(arguments);
          if (typeof args[0] === "function") {
            const cb = args[0];
            args[0] = (desc) => cb(filterDesc(desc));
          }
          const p = orig.apply(this, args);
          if (p && typeof p.then === "function") {
            return p.then((desc) => filterDesc(desc));
          }
          return p;
        };
      } catch (_) {}
    };

    const wrapRtc = (ctorName) => {
      const OrigPC = window[ctorName];
      if (typeof OrigPC !== "function") return;
      try {
        const proto = OrigPC.prototype;
        const origAddEventListener = proto.addEventListener;
        const origOnIceDesc = Object.getOwnPropertyDescriptor(proto, "onicecandidate");

        proto.addEventListener = function (type, listener, options) {
          if (type === "icecandidate" && typeof listener === "function") {
            const wrapped = function (ev) {
              if (ev && ev.candidate && isPrivateHostCandidate(ev.candidate.candidate)) {
                return;
              }
              return listener.call(this, ev);
            };
            return origAddEventListener.call(this, type, wrapped, options);
          }
          return origAddEventListener.call(this, type, listener, options);
        };

        if (origOnIceDesc && origOnIceDesc.set) {
          Object.defineProperty(proto, "onicecandidate", {
            configurable: true,
            get: origOnIceDesc.get,
            set(fn) {
              if (typeof fn !== "function") {
                return origOnIceDesc.set.call(this, fn);
              }
              return origOnIceDesc.set.call(this, function (ev) {
                if (ev && ev.candidate && isPrivateHostCandidate(ev.candidate.candidate)) {
                  return;
                }
                return fn.call(this, ev);
              });
            },
          });
        }

        wrapSdpDescGetter(proto, "localDescription");
        wrapSdpDescGetter(proto, "pendingLocalDescription");
        wrapSdpDescGetter(proto, "currentLocalDescription");
        wrapSdpMethod(proto, "createOffer");
        wrapSdpMethod(proto, "createAnswer");
      } catch (_) {}
    };

    wrapRtc("RTCPeerConnection");
    wrapRtc("webkitRTCPeerConnection");
  }

  if (window.__RP_FP_PROTECT) {
    const seed = (Number(window.__RP_SESSION_SEED) >>> 0) || 0x9e3779b9;

    const applyCanvasNoise = (imgData) => {
      const data = imgData && imgData.data;
      if (!data || data.length === 0) return;
      const step = Math.max(4, Math.floor(data.length / 64) & ~3);
      for (let i = 0; i < data.length; i += step) {
        if (data[i + 3] === 0) continue;
        const h = ((seed ^ Math.imul(i + 1, 2654435761)) >>> 0);
        const ch = h & 3;
        if (ch < 3) {
          const delta = (h & 4) ? 1 : -1;
          const v = data[i + ch] + delta;
          data[i + ch] = v < 0 ? 0 : v > 255 ? 255 : v;
        }
      }
    };

    try {
      const origGetImageData = CanvasRenderingContext2D.prototype.getImageData;
      CanvasRenderingContext2D.prototype.getImageData = function (sx, sy, sw, sh) {
        const img = origGetImageData.apply(this, arguments);
        if (
          this.canvas &&
          this.canvas.width > 0 &&
          this.canvas.height > 0 &&
          this.canvas.width <= 512 &&
          this.canvas.height <= 512
        ) {
          applyCanvasNoise(img);
        }
        return img;
      };
    } catch (_) {}

    try {
      const createNoisyCanvasCopy = (canvas) => {
        if (!canvas || canvas.width <= 0 || canvas.height <= 0 || canvas.width > 512 || canvas.height > 512) {
          return null;
        }
        const tmp = document.createElement("canvas");
        tmp.width = canvas.width;
        tmp.height = canvas.height;
        const tctx = tmp.getContext("2d");
        const sctx = canvas.getContext("2d");
        if (!tctx || !sctx) return null;
        const img = CanvasRenderingContext2D.prototype.getImageData.call(
          sctx,
          0,
          0,
          canvas.width,
          canvas.height
        );
        tctx.putImageData(img, 0, 0);
        return tmp;
      };

      const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
      HTMLCanvasElement.prototype.toDataURL = function () {
        try {
          const tmp = createNoisyCanvasCopy(this);
          if (tmp) return origToDataURL.apply(tmp, arguments);
        } catch (_) {}
        return origToDataURL.apply(this, arguments);
      };

      const origToBlob = HTMLCanvasElement.prototype.toBlob;
      if (typeof origToBlob === "function") {
        HTMLCanvasElement.prototype.toBlob = function () {
          try {
            const tmp = createNoisyCanvasCopy(this);
            if (tmp) return origToBlob.apply(tmp, arguments);
          } catch (_) {}
          return origToBlob.apply(this, arguments);
        };
      }
    } catch (_) {}

    try {
      if (typeof OffscreenCanvas !== "undefined" && OffscreenCanvas.prototype.convertToBlob) {
        const origConvertToBlob = OffscreenCanvas.prototype.convertToBlob;
        OffscreenCanvas.prototype.convertToBlob = function () {
          try {
            if (this.width > 0 && this.height > 0 && this.width <= 512 && this.height <= 512) {
              const sctx = this.getContext("2d");
              if (sctx) {
                const tmp = new OffscreenCanvas(this.width, this.height);
                const tctx = tmp.getContext("2d");
                if (tctx) {
                  const img = sctx.getImageData(0, 0, this.width, this.height);
                  applyCanvasNoise(img);
                  tctx.putImageData(img, 0, 0);
                  return origConvertToBlob.apply(tmp, arguments);
                }
              }
            }
          } catch (_) {}
          return origConvertToBlob.apply(this, arguments);
        };
      }
    } catch (_) {}

    const noisedAudio = new WeakSet();
    const audioNoiseAt = (idx) => {
      const h = ((seed ^ Math.imul(idx + 1, 2654435761)) >>> 0);
      return ((h & 1) ? 1 : -1) * 1e-7;
    };

    try {
      if (typeof AudioBuffer !== "undefined" && AudioBuffer.prototype.getChannelData) {
        const origGetChannelData = AudioBuffer.prototype.getChannelData;
        AudioBuffer.prototype.getChannelData = function () {
          const data = origGetChannelData.apply(this, arguments);
          try {
            if (data && data.length > 0 && !noisedAudio.has(data)) {
              noisedAudio.add(data);
              const step = Math.max(1, Math.floor(data.length / 64));
              for (let i = 0; i < data.length; i += step) {
                data[i] += audioNoiseAt(i);
              }
            }
          } catch (_) {}
          return data;
        };
      }
    } catch (_) {}

    try {
      if (typeof AnalyserNode !== "undefined" && AnalyserNode.prototype.getFloatFrequencyData) {
        const origGetFreq = AnalyserNode.prototype.getFloatFrequencyData;
        AnalyserNode.prototype.getFloatFrequencyData = function (array) {
          const res = origGetFreq.apply(this, arguments);
          try {
            if (array && array.length > 0 && !noisedAudio.has(array)) {
              noisedAudio.add(array);
              const step = Math.max(1, Math.floor(array.length / 32));
              for (let i = 0; i < array.length; i += step) {
                if (Number.isFinite(array[i])) array[i] += audioNoiseAt(i);
              }
            }
          } catch (_) {}
          return res;
        };
      }
    } catch (_) {}

    try {
      if (typeof performance !== "undefined" && typeof performance.now === "function") {
        const origNow = performance.now.bind(performance);
        Object.defineProperty(performance, "now", {
          value: () => Math.round(origNow() * 10) / 10,
          configurable: true,
        });
      }
    } catch (_) {}

    for (const prop of ["colorDepth", "pixelDepth"]) {
      try {
        if (typeof screen !== "undefined" && typeof screen[prop] === "number" && screen[prop] > 24) {
          Object.defineProperty(screen, prop, {
            get: () => 24,
            configurable: true,
          });
        }
      } catch (_) {}
    }

    const wrapWebGL = (Ctor) => {
      if (typeof Ctor !== "function") return;
      try {
        const origGetParam = Ctor.prototype.getParameter;
        Ctor.prototype.getParameter = function (pname) {
          if (pname === 37445) return "Generic";
          if (pname === 37446) return "Generic Renderer";
          return origGetParam.apply(this, arguments);
        };
      } catch (_) {}
    };
    if (typeof WebGLRenderingContext !== "undefined") wrapWebGL(WebGLRenderingContext);
    if (typeof WebGL2RenderingContext !== "undefined") wrapWebGL(WebGL2RenderingContext);

    try {
      const origHC = navigator.hardwareConcurrency;
      if (typeof origHC === "number" && origHC > 4) {
        Object.defineProperty(navigator, "hardwareConcurrency", {
          get: () => 4,
          configurable: true,
        });
      }
    } catch (_) {}

    try {
      const origDM = navigator.deviceMemory;
      if (typeof origDM === "number" && origDM > 4) {
        Object.defineProperty(navigator, "deviceMemory", {
          get: () => 4,
          configurable: true,
        });
      }
    } catch (_) {}
  }

  if (window.__RP_HW_PRIVACY !== false || window.__RP_FP_PROTECT) {
    try {
      const genericConn = {
        effectiveType: "4g",
        rtt: 50,
        downlink: 10,
        saveData: false,
        addEventListener() {},
        removeEventListener() {},
      };
      Object.defineProperty(navigator, "connection", {
        get: () => genericConn,
        configurable: true,
      });
    } catch (_) {}
  }

  if (window.__RP_HW_PRIVACY !== false) {
    try {
      const rejectNotAllowed = () => {
        let err;
        try {
          err = new DOMException("Battery status access blocked", "NotAllowedError");
        } catch (_) {
          err = new Error("NotAllowedError");
          err.name = "NotAllowedError";
        }
        return Promise.reject(err);
      };
      Object.defineProperty(navigator, "getBattery", {
        value: rejectNotAllowed,
        configurable: true,
      });
    } catch (_) {}

    for (const prop of ["usb", "hid", "serial", "bluetooth", "nfc", "keyboard"]) {
      try {
        if (typeof Navigator !== "undefined" && Navigator.prototype && prop in Navigator.prototype) {
          Object.defineProperty(Navigator.prototype, prop, {
            get: () => undefined,
            configurable: true,
          });
        }
      } catch (_) {}
      try {
        if (prop in navigator) {
          Object.defineProperty(navigator, prop, {
            get: () => undefined,
            configurable: true,
          });
        }
      } catch (_) {}
    }

    try {
      const rejectSecurity = () => {
        let err;
        try {
          err = new DOMException("MIDI access blocked", "SecurityError");
        } catch (_) {
          err = new Error("SecurityError");
          err.name = "SecurityError";
        }
        return Promise.reject(err);
      };
      Object.defineProperty(navigator, "requestMIDIAccess", {
        value: rejectSecurity,
        configurable: true,
      });
    } catch (_) {}

    for (const fn of ["getGamepads", "webkitGetGamepads"]) {
      try {
        if (typeof navigator[fn] === "function" || fn in navigator) {
          Object.defineProperty(navigator, fn, {
            value: () => [],
            configurable: true,
          });
        }
      } catch (_) {}
    }

    try {
      if (navigator.mediaDevices && typeof navigator.mediaDevices.enumerateDevices === "function") {
        Object.defineProperty(navigator.mediaDevices, "enumerateDevices", {
          value: () => Promise.resolve([]),
          configurable: true,
        });
      }
    } catch (_) {}

    try {
      if (navigator.userAgentData && typeof navigator.userAgentData.getHighEntropyValues === "function") {
        const uad = navigator.userAgentData;
        Object.defineProperty(uad, "getHighEntropyValues", {
          value: () =>
            Promise.resolve({
              brands: Array.isArray(uad.brands) ? uad.brands.slice() : [],
              mobile: !!uad.mobile,
              platform: uad.platform || "",
            }),
          configurable: true,
        });
      }
    } catch (_) {}
  }

  // 1. Inject custom userContent.css & cosmetic ad-hiding if enabled
  const injectUserCss = () => {
    const parent = document.head || document.documentElement;
    if (!parent) return;
    if (window.__RP_USER_CONTENT_CSS) {
      if (!document.getElementById("rustplorer-user-content-css")) {
        const style = document.createElement("style");
        style.id = "rustplorer-user-content-css";
        style.textContent = window.__RP_USER_CONTENT_CSS;
        parent.appendChild(style);
      }
    }
    if (
      window.__RP_ADBLOCK_ENABLED &&
      !location.protocol.startsWith("rustplorer") &&
      !location.hostname.startsWith("rustplorer.") &&
      !document.getElementById("rp-cosmetic-adblock")
    ) {
      const adCss = document.createElement("style");
      adCss.id = "rp-cosmetic-adblock";
      adCss.textContent = `
        ins.adsbygoogle, [id^="google_ads_iframe"], [id^="div-gpt-ad"],
        .adsbygoogle, .ad-banner, .ad-container, .advertisement,
        [data-ad-slot], [aria-label="advertisement"], .taboola-widget, .outbrain-widget {
          display: none !important;
        }
      `;
      parent.appendChild(adCss);
    }
  };

  // Next-Gen Force Dark Mode + Picture-in-Picture helpers
  window.__rpSetForceDark = (enabled) => {
    const existing = document.getElementById("rp-force-dark");
    if (!enabled) {
      if (existing) existing.remove();
      return;
    }
    if (
      location.protocol.startsWith("rustplorer") ||
      location.hostname.startsWith("rustplorer.")
    ) {
      return;
    }
    if (!existing) {
      const st = document.createElement("style");
      st.id = "rp-force-dark";
      st.textContent = `
        html { filter: invert(0.92) hue-rotate(180deg) !important; background: #111 !important; }
        img:not(picture img), video, picture, canvas, svg image, [style*="background-image"] {
          filter: invert(1) hue-rotate(180deg) !important;
        }
      `;
      (document.head || document.documentElement)?.appendChild(st);
    }
  };

  window.__rpTogglePip = async () => {
    try {
      if (document.pictureInPictureElement) {
        await document.exitPictureInPicture();
        return;
      }
      const videos = Array.from(document.querySelectorAll("video"));
      const target = videos.find((v) => !v.paused && !v.ended) || videos[0];
      if (!target) {
        post({ cmd: "page_toast", message: "No video found on this page for Picture-in-Picture" });
        return;
      }
      if (target.disablePictureInPicture) target.disablePictureInPicture = false;
      await target.requestPictureInPicture();
    } catch (_) {
      post({ cmd: "page_toast", message: "Picture-in-Picture unavailable on this video" });
    }
  };

  // 2. Network-level JS Ad/Tracker Blocker (batched IPC reporting)
  const blockedDomains = new Set(window.__RP_ADBLOCK_DOMAINS || []);
  let pendingBlocked = 0;
  let flushTimer = null;

  const queueBlockedIncrement = () => {
    pendingBlocked += 1;
    if (!flushTimer) {
      flushTimer = setTimeout(() => {
        const count = pendingBlocked;
        pendingBlocked = 0;
        flushTimer = null;
        if (count > 0) {
          post({ cmd: "page_blocked_increment", tab_id: TAB_ID, count });
        }
      }, 1500);
    }
  };

  const shouldBlockUrl = (urlStr) => {
    if (!window.__RP_ADBLOCK_ENABLED || !urlStr) return false;
    try {
      const u = new URL(urlStr, location.href);
      if (u.hostname === location.hostname) return false;
      const host = u.hostname.toLowerCase();
      if (blockedDomains.has(host)) return true;
      const parts = host.split(".");
      for (let i = 1; i < parts.length - 1; i++) {
        if (blockedDomains.has(parts.slice(i).join("."))) return true;
      }
    } catch (_) {}
    return false;
  };

  if (window.__RP_ADBLOCK_ENABLED && blockedDomains.size > 0) {
    const origFetch = window.fetch;
    if (typeof origFetch === "function") {
      window.fetch = function (input) {
        const url = typeof input === "string" ? input : input?.url || "";
        if (shouldBlockUrl(url)) {
          queueBlockedIncrement();
          return Promise.reject(new TypeError("Blocked by Rustplorer Privacy Shield"));
        }
        return origFetch.apply(this, arguments);
      };
    }

    const origOpen = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (_method, url) {
      if (shouldBlockUrl(String(url))) {
        this.__rpBlocked = true;
        queueBlockedIncrement();
      } else {
        this.__rpBlocked = false;
      }
      return origOpen.apply(this, arguments);
    };
    const origSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.send = function () {
      if (this.__rpBlocked) {
        this.abort();
        return;
      }
      return origSend.apply(this, arguments);
    };

    if (navigator.sendBeacon) {
      const origBeacon = navigator.sendBeacon.bind(navigator);
      navigator.sendBeacon = function (url, data) {
        if (shouldBlockUrl(String(url))) {
          queueBlockedIncrement();
          return false;
        }
        return origBeacon(url, data);
      };
    }
  }

  // Sync HTML5 video/element fullscreen (including inside embedded iframes) with OS window fullscreen
  const reportFullscreen = (forced) => {
    const active =
      typeof forced === "boolean"
        ? forced
        : Boolean(
            document.fullscreenElement ||
              document.webkitFullscreenElement ||
              document.mozFullScreenElement
          );
    post({ cmd: "page_fullscreen", active });
  };
  document.addEventListener("fullscreenchange", () => reportFullscreen());
  document.addEventListener("webkitfullscreenchange", () => reportFullscreen());
  document.addEventListener("mozfullscreenchange", () => reportFullscreen());
  document.addEventListener("webkitbeginfullscreen", () => reportFullscreen(true), true);
  document.addEventListener("webkitendfullscreen", () => reportFullscreen(false), true);

  if (Element.prototype.requestFullscreen) {
    const origReqFs = Element.prototype.requestFullscreen;
    Element.prototype.requestFullscreen = function () {
      const p = origReqFs.apply(this, arguments);
      if (p && typeof p.then === "function") {
        p.then(() => reportFullscreen(true)).catch(() => {});
      }
      return p;
    };
  }
  if (Document.prototype.exitFullscreen) {
    const origExitFs = Document.prototype.exitFullscreen;
    Document.prototype.exitFullscreen = function () {
      const p = origExitFs.apply(this, arguments);
      if (p && typeof p.then === "function") {
        p.then(() => reportFullscreen(false)).catch(() => {});
      }
      return p;
    };
  }

  // Only run UI/meta/media/navigation/shortcut hooks in the top frame!
  if (!isTopFrame) {
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", injectUserCss, { once: true });
    } else {
      injectUserCss();
    }
    return;
  }

  // 3. Persistent Tab Mute & Event-Driven Meta Reporting (Zero setInterval polling)
  let isTabMuted = Boolean(window.__RP_TAB_MUTED);
  let lastFavicon = "";
  let lastAudio = false;
  let lastMixed = false;
  let lastDomReady = false;
  let metaScheduled = false;

  const enforceMuteOnMedia = (el) => {
    if (el && (el.tagName === "AUDIO" || el.tagName === "VIDEO")) {
      if (el.muted !== isTabMuted) {
        el.muted = isTabMuted;
      }
    }
  };

  const enforceMuteAll = () => {
    document.querySelectorAll("audio, video").forEach(enforceMuteOnMedia);
  };

  const computeAndReportMeta = () => {
    metaScheduled = false;
    let favicon = "";
    const iconLink = document.querySelector(
      'link[rel="icon"], link[rel="shortcut icon"], link[rel~="icon"]'
    );
    if (iconLink && iconLink.href) {
      favicon = iconLink.href;
    } else if (location.protocol.startsWith("http")) {
      favicon = `${location.origin}/favicon.ico`;
    }
    if (favicon.length > 8192) {
      favicon = "";
    }

    let mixed = false;
    if (location.protocol === "https:") {
      if (
        document.querySelector(
          "img[src^='http://'], script[src^='http://'], iframe[src^='http://']"
        )
      ) {
        mixed = true;
      }
    }

    let audioPlaying = false;
    document.querySelectorAll("audio, video").forEach((m) => {
      if (!m.paused && !m.ended && !m.muted && m.volume > 0) {
        audioPlaying = true;
      }
    });

    const domReady = document.readyState !== "loading";
    if (
      favicon !== lastFavicon ||
      audioPlaying !== lastAudio ||
      mixed !== lastMixed ||
      domReady !== lastDomReady
    ) {
      lastFavicon = favicon;
      lastAudio = audioPlaying;
      lastMixed = mixed;
      lastDomReady = domReady;
      post({
        cmd: "page_meta",
        tab_id: TAB_ID,
        favicon: favicon || null,
        audio_playing: audioPlaying,
        mixed_content: mixed,
        dom_ready: domReady,
      });
    }
  };

  const scheduleMeta = () => {
    if (metaScheduled) return;
    metaScheduled = true;
    setTimeout(computeAndReportMeta, 120);
  };

  window.__rpSetMuted = (muted) => {
    isTabMuted = !!muted;
    enforceMuteAll();
    scheduleMeta();
  };

  // Capture media playback/volume events so SPAs like YouTube cannot unmute a muted tab
  document.addEventListener(
    "play",
    (e) => {
      if (isTabMuted) enforceMuteOnMedia(e.target);
      scheduleMeta();
    },
    true
  );
  document.addEventListener("pause", scheduleMeta, true);
  document.addEventListener("ended", scheduleMeta, true);
  document.addEventListener(
    "volumechange",
    (e) => {
      if (isTabMuted) enforceMuteOnMedia(e.target);
      scheduleMeta();
    },
    true
  );

  // 4. SPA Navigation Tracking (pushState / replaceState / popstate)
  let lastReportedHref = location.href;
  const reportSpaUrl = () => {
    const href = location.href;
    if (href && href !== lastReportedHref) {
      lastReportedHref = href;
      post({
        cmd: "page_spa_nav",
        tab_id: TAB_ID,
        url: href,
        title: document.title || "",
      });
      scheduleMeta();
    }
  };

  const origPushState = history.pushState;
  history.pushState = function () {
    const ret = origPushState.apply(this, arguments);
    reportSpaUrl();
    return ret;
  };
  const origReplaceState = history.replaceState;
  history.replaceState = function () {
    const ret = origReplaceState.apply(this, arguments);
    reportSpaUrl();
    return ret;
  };
  window.addEventListener("popstate", reportSpaUrl);
  window.addEventListener("hashchange", reportSpaUrl);
  window.addEventListener("yt-navigate-finish", reportSpaUrl);

  // 5. Find-in-Page Highlighter
  let findMatches = [];
  let findIndex = -1;

  const ensureFindStyle = () => {
    if (document.getElementById("rp-find-style")) return;
    const st = document.createElement("style");
    st.id = "rp-find-style";
    st.textContent = `
      mark.rp-find-match { background: #fde047; color: #111; border-radius: 2px; padding: 0 1px; }
      mark.rp-find-match.rp-find-active { background: #4c8bf5; color: #fff; box-shadow: 0 0 0 2px #111, 0 0 0 3.5px #fff; }
      mark.rp-find-match.rp-find-dim { background: transparent; color: inherit; }
    `;
    (document.head || document.documentElement).appendChild(st);
  };

  window.__rpFindClear = () => {
    findMatches.forEach((mark) => {
      const parent = mark.parentNode;
      if (parent) {
        parent.replaceChild(document.createTextNode(mark.textContent || ""), mark);
        parent.normalize();
      }
    });
    findMatches = [];
    findIndex = -1;
    post({ cmd: "page_find_result", tab_id: TAB_ID, current: 0, total: 0 });
  };

  const activateFindMatch = (idx) => {
    if (findMatches.length === 0) return;
    findMatches.forEach((m) => m.classList.remove("rp-find-active"));
    findIndex = ((idx % findMatches.length) + findMatches.length) % findMatches.length;
    const target = findMatches[findIndex];
    target.classList.add("rp-find-active");
    target.classList.remove("rp-find-dim");
    target.scrollIntoView({ behavior: "smooth", block: "center" });
    post({
      cmd: "page_find_result",
      tab_id: TAB_ID,
      current: findIndex + 1,
      total: findMatches.length,
    });
  };

  window.__rpFind = (query, opts = {}) => {
    window.__rpFindClear();
    if (!query || !document.body) return;
    ensureFindStyle();

    const q = opts.caseSensitive ? query : query.toLowerCase();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        const tag = node.parentElement?.tagName;
        if (!tag || ["SCRIPT", "STYLE", "NOSCRIPT", "TEXTAREA", "INPUT"].includes(tag)) {
          return NodeFilter.FILTER_REJECT;
        }
        return node.nodeValue && node.nodeValue.trim()
          ? NodeFilter.FILTER_ACCEPT
          : NodeFilter.FILTER_SKIP;
      },
    });

    const nodes = [];
    let n;
    while ((n = walker.nextNode())) nodes.push(n);

    for (const textNode of nodes) {
      const val = textNode.nodeValue || "";
      const hay = opts.caseSensitive ? val : val.toLowerCase();
      let start = 0;
      let pos = hay.indexOf(q, start);
      if (pos === -1) continue;

      const frag = document.createDocumentFragment();
      while (pos !== -1) {
        if (pos > start) frag.appendChild(document.createTextNode(val.slice(start, pos)));
        const mark = document.createElement("mark");
        mark.className = "rp-find-match" + (opts.highlightAll === false ? " rp-find-dim" : "");
        mark.textContent = val.slice(pos, pos + query.length);
        frag.appendChild(mark);
        findMatches.push(mark);
        start = pos + query.length;
        pos = hay.indexOf(q, start);
      }
      if (start < val.length) frag.appendChild(document.createTextNode(val.slice(start)));
      textNode.parentNode?.replaceChild(frag, textNode);
    }

    if (findMatches.length > 0) {
      activateFindMatch(0);
    } else {
      post({ cmd: "page_find_result", tab_id: TAB_ID, current: 0, total: 0 });
    }
  };

  window.__rpFindNext = () => activateFindMatch(findIndex + 1);
  window.__rpFindPrev = () => activateFindMatch(findIndex - 1);

  // 6. Reader Mode Article Extractor
  window.__rpExtractReader = () => {
    const candidates = Array.from(
      document.querySelectorAll(
        "article, main, [role='main'], .post-content, .article-body, .entry-content"
      )
    );
    let bestEl = candidates[0] || null;
    if (!bestEl) {
      let bestScore = 0;
      document.querySelectorAll("div, section").forEach((el) => {
        const len = (el.innerText || "").trim().length;
        const pCount = el.querySelectorAll("p").length;
        const score = len + pCount * 120;
        if (score > bestScore && len > 250) {
          bestScore = score;
          bestEl = el;
        }
      });
    }
    const sourceEl = bestEl || document.body;
    const clone = sourceEl.cloneNode(true);
    clone
      .querySelectorAll(
        "script, style, nav, aside, footer, header, form, iframe, .ads, .advertisement"
      )
      .forEach((el) => el.remove());

    const bylineEl = document.querySelector(
      "[rel='author'], .author, .byline, meta[name='author']"
    );
    const byline = bylineEl ? (bylineEl.content || bylineEl.textContent || "").trim() : "";
    const siteMeta = document.querySelector("meta[property='og:site_name']");
    const siteName = siteMeta ? siteMeta.content : location.hostname;

    post({
      cmd: "page_reader_extracted",
      tab_id: TAB_ID,
      article: {
        title: document.title || location.hostname,
        byline,
        site_name: siteName,
        content_html: clone.innerHTML,
        text_length: (clone.textContent || "").trim().length,
        source_url: location.href,
      },
    });
  };

  // 7. Region Screenshot Overlay Selector
  window.__rpStartRegionSelect = () => {
    if (document.getElementById("rp-region-overlay")) return;
    const overlay = document.createElement("div");
    overlay.id = "rp-region-overlay";
    overlay.style.cssText =
      "position:fixed;inset:0;z-index:2147483647;background:rgba(0,0,0,0.32);cursor:crosshair;";
    const box = document.createElement("div");
    box.style.cssText =
      "position:fixed;border:2px dashed #4c8bf5;background:rgba(76,139,245,0.14);display:none;pointer-events:none;";
    overlay.appendChild(box);
    document.documentElement.appendChild(overlay);

    let startX = 0,
      startY = 0,
      dragging = false;
    const dpr = window.devicePixelRatio || 1;
    const cleanup = () => {
      overlay.remove();
      window.removeEventListener("keydown", onKeyDown);
    };
    const onKeyDown = (e) => {
      if (e.key === "Escape") cleanup();
    };
    window.addEventListener("keydown", onKeyDown);

    overlay.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      cleanup();
    });
    overlay.addEventListener("mousedown", (e) => {
      if (e.button !== 0) return;
      dragging = true;
      startX = e.clientX;
      startY = e.clientY;
      box.style.display = "block";
      box.style.left = `${startX}px`;
      box.style.top = `${startY}px`;
      box.style.width = "0px";
      box.style.height = "0px";
    });
    overlay.addEventListener("mousemove", (e) => {
      if (!dragging) return;
      const x = Math.min(startX, e.clientX);
      const y = Math.min(startY, e.clientY);
      const w = Math.abs(e.clientX - startX);
      const h = Math.abs(e.clientY - startY);
      box.style.left = `${x}px`;
      box.style.top = `${y}px`;
      box.style.width = `${w}px`;
      box.style.height = `${h}px`;
    });
    overlay.addEventListener("mouseup", (e) => {
      if (!dragging) return;
      dragging = false;
      const x = Math.round(Math.min(startX, e.clientX) * dpr);
      const y = Math.round(Math.min(startY, e.clientY) * dpr);
      const w = Math.round(Math.abs(e.clientX - startX) * dpr);
      const h = Math.round(Math.abs(e.clientY - startY) * dpr);
      cleanup();
      if (w > 8 && h > 8) {
        setTimeout(() => {
          post({ cmd: "page_region_selected", region: { x, y, width: w, height: h } });
        }, 60);
      }
    });
  };

  // 8. Middle-Mouse-Button Link -> New Tab + Alt+Click -> Split Peek + Link Hover Status Pill
  const findMiddleClickUrl = (target) => {
    const link = target && target.closest ? target.closest("a[href]") : null;
    if (!link) return null;
    const rawHref = (link.getAttribute("href") || "").trim();
    if (!rawHref || rawHref.startsWith("#") || rawHref.toLowerCase().startsWith("javascript:")) {
      return null;
    }
    try {
      const resolved = new URL(rawHref, location.href);
      if (!["http:", "https:", "about:", "rustplorer:"].includes(resolved.protocol)) {
        return null;
      }
      return resolved.href;
    } catch (_) {
      return null;
    }
  };

  window.addEventListener(
    "mousedown",
    (e) => {
      if (e.button !== 1) return;
      if (findMiddleClickUrl(e.target)) {
        e.preventDefault();
      }
    },
    true
  );

  window.addEventListener(
    "auxclick",
    (e) => {
      if (e.button !== 1) return;
      const resolved = findMiddleClickUrl(e.target);
      if (resolved) {
        e.preventDefault();
        e.stopPropagation();
        post({ cmd: "open_link_in_tab", url: resolved, active: !!e.shiftKey });
      }
    },
    true
  );

  // Alt+LeftClick opens link instantly in Split View
  window.addEventListener(
    "click",
    (e) => {
      if (!e.altKey || e.button !== 0 || e.ctrlKey || e.metaKey) return;
      const resolved = findMiddleClickUrl(e.target);
      if (resolved) {
        e.preventDefault();
        e.stopPropagation();
        post({ cmd: "open_link_in_split", url: resolved });
      }
    },
    true
  );

  // Arc/Firefox-style bottom-left hover URL preview pill
  let hoverPill = null;
  let hoverTimer = null;
  const ensureHoverPill = () => {
    if (hoverPill || !document.body) return hoverPill;
    hoverPill = document.createElement("div");
    hoverPill.id = "rp-link-pill";
    hoverPill.style.cssText =
      "position:fixed;left:8px;bottom:8px;max-width:58vw;padding:3px 9px;border-radius:7px;" +
      "background:rgba(20,19,27,0.92);color:#e6e6f0;border:1px solid rgba(255,255,255,0.12);" +
      "font:11.5px/1.35 system-ui,-apple-system,sans-serif;white-space:nowrap;overflow:hidden;" +
      "text-overflow:ellipsis;pointer-events:none;z-index:2147483646;opacity:0;transition:opacity 0.12s ease;" +
      "box-shadow:0 4px 14px rgba(0,0,0,0.35);";
    document.body.appendChild(hoverPill);
    return hoverPill;
  };
  document.addEventListener(
    "mouseover",
    (e) => {
      const link = e.target && e.target.closest ? e.target.closest("a[href]") : null;
      if (!link) return;
      const href = findMiddleClickUrl(link);
      if (!href) return;
      clearTimeout(hoverTimer);
      const pill = ensureHoverPill();
      if (pill) {
        pill.textContent = href.replace(/^https?:\/\//, "");
        pill.style.opacity = "1";
      }
    },
    true
  );
  document.addEventListener(
    "mouseout",
    (e) => {
      if (!hoverPill) return;
      const link = e.target && e.target.closest ? e.target.closest("a[href]") : null;
      if (link) {
        hoverTimer = setTimeout(() => {
          if (hoverPill) hoverPill.style.opacity = "0";
        }, 60);
      }
    },
    true
  );

  // 9. Forward Browser Keyboard Shortcuts (with repeat and AltGr guards)
  window.addEventListener("keydown", (e) => {
    if (e.repeat) return;
    if (e.getModifierState && e.getModifierState("AltGraph")) return;
    const k = e.key;
    const low = k.length === 1 ? k.toLowerCase() : k;
    const isBrowserCombo =
      k === "F12" ||
      k === "F11" ||
      k === "F9" ||
      ((e.ctrlKey || e.metaKey) &&
        [
          "t",
          "w",
          "n",
          "l",
          "r",
          "f",
          "d",
          "h",
          "j",
          "k",
          "o",
          "p",
          "a",
          "b",
          "c",
          "s",
          "e",
          "i",
          "m",
          "g",
          "u",
          "1",
          "2",
          "3",
          "4",
          "5",
          "6",
          "7",
          "8",
          "9",
          ",",
          "+",
          "=",
          "-",
          "0",
          "Tab",
        ].includes(low)) ||
      (e.altKey && ["ArrowLeft", "ArrowRight", "Home", "r", "p", "n", "d"].includes(low.length === 1 ? low : k));

    if (isBrowserCombo) {
      if (
        (e.ctrlKey || e.metaKey) &&
        !e.shiftKey &&
        !e.altKey &&
        ["a", "c", "v", "x", "z"].includes(low)
      ) {
        return;
      }
      e.preventDefault();
      post({
        cmd: "page_shortcut",
        ctrl: e.ctrlKey || e.metaKey,
        shift: e.shiftKey,
        alt: e.altKey,
        key: k,
      });
    }
  });

  const initObservers = () => {
    injectUserCss();
    enforceMuteAll();
    scheduleMeta();

    if (document.head) {
      const headObs = new MutationObserver(() => scheduleMeta());
      headObs.observe(document.head, { childList: true });
    }
    if (isTabMuted && document.body) {
      const mediaObs = new MutationObserver((mutations) => {
        for (const m of mutations) {
          for (const node of m.addedNodes) {
            if (node.nodeType === 1) {
              enforceMuteOnMedia(node);
              node.querySelectorAll?.("audio, video").forEach(enforceMuteOnMedia);
            }
          }
        }
      });
      mediaObs.observe(document.body, { childList: true, subtree: true });
    }
  };

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", initObservers, { once: true });
  } else {
    initObservers();
  }
  window.addEventListener("load", () => {
    enforceMuteAll();
    scheduleMeta();
  });
})();
