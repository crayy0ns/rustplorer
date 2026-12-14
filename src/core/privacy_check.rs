use crate::config::PrivacyConfig;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};
use url::{Host, Url};

/// Engine-level privacy flags locked at process startup when WebView2 initializes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupEngineFlags {
    pub dns_mode: String,
    pub dns_endpoint: Option<String>,
    pub block_webrtc_ip_leak: bool,
    pub block_third_party_cookies: bool,
    pub block_hardware_apis: bool,
    pub strict_tracking_prevention: bool,
}

impl StartupEngineFlags {
    /// Captures the effective startup flags from a `PrivacyConfig`.
    pub fn from_config(config: &PrivacyConfig) -> Self {
        let dns_endpoint = resolve_doh_url(
            &config.dns_mode,
            &config.dns_provider,
            &config.dns_custom_url,
        );
        let dns_mode = if dns_endpoint.is_some() {
            "doh".to_string()
        } else {
            "system".to_string()
        };
        Self {
            dns_mode,
            dns_endpoint,
            block_webrtc_ip_leak: config.block_webrtc_ip_leak,
            block_third_party_cookies: config.block_third_party_cookies,
            block_hardware_apis: config.block_hardware_apis,
            strict_tracking_prevention: config.strict_tracking_prevention,
        }
    }
}

/// Individual privacy check item displayed on `about:privacy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyCheckItem {
    pub id: String,
    pub label: String,
    pub status: String,
    pub detail: String,
}

/// Result of a live DNS-over-HTTPS (RFC 8484) endpoint probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsProbeResult {
    pub mode: String,
    pub endpoint: Option<String>,
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub answer_count: Option<u16>,
    pub detail: String,
}

/// Full privacy posture report pushed to `about:privacy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivacyReport {
    pub score: u8,
    pub grade: String,
    pub adblock_rules: usize,
    pub blocked_session_total: usize,
    pub restart_required: bool,
    pub active_dns_mode: String,
    pub active_dns_endpoint: Option<String>,
    pub config: PrivacyConfig,
    pub checks: Vec<PrivacyCheckItem>,
    pub dns_probe: Option<DnsProbeResult>,
}

/// Resolves and strictly validates a DoH endpoint URL for the given mode, provider, and custom URL.
///
/// Returns `None` when `mode` is not `"doh"`, the provider is unknown, or a custom URL fails
/// HTTPS-only, syntax, control-character, or public-host validation.
pub fn resolve_doh_url(mode: &str, provider: &str, custom_url: &str) -> Option<String> {
    if !mode.trim().eq_ignore_ascii_case("doh") {
        return None;
    }

    let prov = provider.trim().to_ascii_lowercase();
    match prov.as_str() {
        "cloudflare" => Some("https://cloudflare-dns.com/dns-query".to_string()),
        "quad9" => Some("https://dns.quad9.net/dns-query".to_string()),
        "google" => Some("https://dns.google/dns-query".to_string()),
        "adguard" => Some("https://dns.adguard-dns.com/dns-query".to_string()),
        "mullvad" => Some("https://dns.mullvad.net/dns-query".to_string()),
        "custom" => validate_custom_doh_url(custom_url),
        _ => None,
    }
}

/// Returns `true` if `url` is a valid public `https://` DoH endpoint without whitespace, quotes, or control chars.
pub fn is_valid_custom_doh_url(url: &str) -> bool {
    validate_custom_doh_url(url).is_some()
}

fn validate_custom_doh_url(raw: &str) -> Option<String> {
    if raw.chars().any(|c| c.is_control()) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\'')
    {
        return None;
    }

    let parsed = Url::parse(trimmed).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }

    let host = parsed.host()?;
    if is_disallowed_doh_host(&host) {
        return None;
    }

    Some(parsed.into())
}

fn is_disallowed_doh_host(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower == "ip6-localhost"
        }
        Host::Ipv4(ip) => is_disallowed_ipv4(*ip),
        Host::Ipv6(ip) => is_disallowed_ipv6(*ip),
    }
}

fn is_disallowed_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64;
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || is_cgnat
}

fn is_disallowed_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_disallowed_ipv4(v4);
    }
    let segs = ip.segments();
    let is_unique_local = (segs[0] & 0xfe00) == 0xfc00;
    let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
    ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || is_unique_local || is_link_local
}

/// Computes a deterministic 0–100 privacy score, letter grade, feature checks, and restart flag.
pub fn compute_privacy_report(
    config: &PrivacyConfig,
    startup_flags: &StartupEngineFlags,
    adblock_rules: usize,
    blocked_session_total: usize,
    dns_probe: Option<DnsProbeResult>,
) -> PrivacyReport {
    let saved_doh = resolve_doh_url(
        &config.dns_mode,
        &config.dns_provider,
        &config.dns_custom_url,
    );
    let saved_dns_is_doh = config.dns_mode.trim().eq_ignore_ascii_case("doh");

    let restart_required = saved_doh != startup_flags.dns_endpoint
        || (saved_dns_is_doh && saved_doh.is_some() && startup_flags.dns_mode != "doh")
        || (!saved_dns_is_doh && startup_flags.dns_mode == "doh")
        || config.block_webrtc_ip_leak != startup_flags.block_webrtc_ip_leak
        || config.block_third_party_cookies != startup_flags.block_third_party_cookies
        || config.block_hardware_apis != startup_flags.block_hardware_apis
        || config.strict_tracking_prevention != startup_flags.strict_tracking_prevention;

    let mut score: u8 = 0;
    let mut checks = Vec::with_capacity(11);

    // --- Connection Privacy ---
    // 1. Network Subresource Ad & Tracker Blocker (20 pts)
    if config.adblock_enabled {
        score = score.saturating_add(20);
        checks.push(PrivacyCheckItem {
            id: "adblock".into(),
            label: "Network Subresource Ad & Tracker Blocker".into(),
            status: "pass".into(),
            detail: format!("{adblock_rules} active filter rules; {blocked_session_total} blocked this session"),
        });
    } else {
        checks.push(PrivacyCheckItem {
            id: "adblock".into(),
            label: "Network Subresource Ad & Tracker Blocker".into(),
            status: "off".into(),
            detail: "Disabled — trackers and ads are allowed".into(),
        });
    }

    // 2. DNS-over-HTTPS (15 pts)
    if saved_dns_is_doh {
        if let Some(ref url) = saved_doh {
            score = score.saturating_add(15);
            let detail = if startup_flags.dns_endpoint.as_deref() == Some(url.as_str()) {
                format!("Encrypted DoH active via {url}")
            } else {
                format!("Configured for {url} (restart required to apply to WebView2)")
            };
            checks.push(PrivacyCheckItem {
                id: "dns".into(),
                label: "DNS-over-HTTPS (DoH)".into(),
                status: if startup_flags.dns_endpoint.as_deref() == Some(url.as_str()) {
                    "pass".into()
                } else {
                    "warn".into()
                },
                detail,
            });
        } else {
            checks.push(PrivacyCheckItem {
                id: "dns".into(),
                label: "DNS-over-HTTPS (DoH)".into(),
                status: "warn".into(),
                detail: "DoH selected but custom URL is invalid or non-public HTTPS".into(),
            });
        }
    } else {
        checks.push(PrivacyCheckItem {
            id: "dns".into(),
            label: "DNS-over-HTTPS (DoH)".into(),
            status: "off".into(),
            detail: "Using System DNS resolver (unencrypted or OS-configured)".into(),
        });
    }

    // 3. HTTPS-Only Mode (10 pts)
    if config.https_only {
        score = score.saturating_add(10);
        checks.push(PrivacyCheckItem {
            id: "https_only".into(),
            label: "HTTPS-Only Mode".into(),
            status: "pass".into(),
            detail: "Plain HTTP navigations and active mixed content are blocked".into(),
        });
    } else {
        checks.push(PrivacyCheckItem {
            id: "https_only".into(),
            label: "HTTPS-Only Mode".into(),
            status: "warn".into(),
            detail: "Off — unencrypted HTTP connections are permitted".into(),
        });
    }

    // 4. WebRTC IP Leak Guard (10 pts)
    if config.block_webrtc_ip_leak {
        score = score.saturating_add(10);
        let needs_restart = config.block_webrtc_ip_leak != startup_flags.block_webrtc_ip_leak;
        checks.push(PrivacyCheckItem {
            id: "webrtc".into(),
            label: "WebRTC IP Leak Guard".into(),
            status: if needs_restart { "warn".into() } else { "pass".into() },
            detail: if needs_restart {
                "JS ICE filter active; restart required for WebView2 UDP policy".into()
            } else {
                "Private LAN/mDNS ICE candidates blocked".into()
            },
        });
    } else {
        checks.push(PrivacyCheckItem {
            id: "webrtc".into(),
            label: "WebRTC IP Leak Guard".into(),
            status: "off".into(),
            detail: "Disabled — WebRTC may expose local LAN IP addresses".into(),
        });
    }

    // 5. HTTP Sec-GPC / DNT & Cross-Origin Referer Trimming (10 pts: 5 + 5)
    match (config.do_not_track, config.strip_cross_origin_referrer) {
        (true, true) => {
            score = score.saturating_add(10);
            checks.push(PrivacyCheckItem {
                id: "gpc_dnt".into(),
                label: "HTTP Sec-GPC / DNT & Referer Trimming".into(),
                status: "pass".into(),
                detail: "Sec-GPC: 1, DNT: 1 headers injected and cross-origin Referer trimmed".into(),
            });
        }
        (true, false) => {
            score = score.saturating_add(5);
            checks.push(PrivacyCheckItem {
                id: "gpc_dnt".into(),
                label: "HTTP Sec-GPC / DNT & Referer Trimming".into(),
                status: "warn".into(),
                detail: "Sec-GPC/DNT active, but cross-origin Referer trimming is off".into(),
            });
        }
        (false, true) => {
            score = score.saturating_add(5);
            checks.push(PrivacyCheckItem {
                id: "gpc_dnt".into(),
                label: "HTTP Sec-GPC / DNT & Referer Trimming".into(),
                status: "warn".into(),
                detail: "Cross-origin Referer trimmed, but Sec-GPC/DNT signals are off".into(),
            });
        }
        (false, false) => {
            checks.push(PrivacyCheckItem {
                id: "gpc_dnt".into(),
                label: "HTTP Sec-GPC / DNT & Referer Trimming".into(),
                status: "off".into(),
                detail: "Disabled — GPC/DNT headers and Referer trimming are off".into(),
            });
        }
    }

    // 6. Strict Tracking Prevention & 3rd-Party Cookie Blocking (10 pts: 5 + 5)
    match (config.strict_tracking_prevention, config.block_third_party_cookies) {
        (true, true) => {
            score = score.saturating_add(10);
            let needs_restart = config.block_third_party_cookies != startup_flags.block_third_party_cookies
                || config.strict_tracking_prevention != startup_flags.strict_tracking_prevention;
            checks.push(PrivacyCheckItem {
                id: "cookies".into(),
                label: "Strict Tracking Prevention & 3P Cookies".into(),
                status: if needs_restart { "warn".into() } else { "pass".into() },
                detail: if needs_restart {
                    "Enabled in config (restart required to apply to WebView2)".into()
                } else {
                    "WebView2 Strict tracking prevention and 3P cookie blocking active".into()
                },
            });
        }
        (true, false) => {
            score = score.saturating_add(5);
            checks.push(PrivacyCheckItem {
                id: "cookies".into(),
                label: "Strict Tracking Prevention & 3P Cookies".into(),
                status: "warn".into(),
                detail: "Strict tracking prevention active; 3P cookie blocking is off".into(),
            });
        }
        (false, true) => {
            score = score.saturating_add(5);
            checks.push(PrivacyCheckItem {
                id: "cookies".into(),
                label: "Strict Tracking Prevention & 3P Cookies".into(),
                status: "warn".into(),
                detail: "3P cookies blocked; WebView2 tracking prevention set to Balanced".into(),
            });
        }
        (false, false) => {
            checks.push(PrivacyCheckItem {
                id: "cookies".into(),
                label: "Strict Tracking Prevention & 3P Cookies".into(),
                status: "off".into(),
                detail: "Balanced tracking prevention; third-party cookies allowed".into(),
            });
        }
    }

    // 7. Telemetry & Background Networking Disabled (always active, informational)
    checks.push(PrivacyCheckItem {
        id: "telemetry".into(),
        label: "Telemetry & Background Networking Disabled".into(),
        status: "pass".into(),
        detail: "Background networking, pings, metrics reporting, and DNS prefetch disabled".into(),
    });

    // 8. Clear History on Exit (5 pts)
    if config.clear_on_exit {
        score = score.saturating_add(5);
        checks.push(PrivacyCheckItem {
            id: "clear_on_exit".into(),
            label: "Clear History on Exit".into(),
            status: "pass".into(),
            detail: "Browsing history is wiped automatically on clean exit".into(),
        });
    } else {
        checks.push(PrivacyCheckItem {
            id: "clear_on_exit".into(),
            label: "Clear History on Exit".into(),
            status: "off".into(),
            detail: "Off — browsing history persists across sessions".into(),
        });
    }

    // --- Hardware Privacy ---
    // 9. Default-Deny Device Permissions (5 pts)
    if config.block_device_permissions {
        score = score.saturating_add(5);
        checks.push(PrivacyCheckItem {
            id: "device_permissions".into(),
            label: "Default-Deny Device Permissions".into(),
            status: "pass".into(),
            detail: "Camera, mic, geolocation, notifications, sensors, MIDI, and clipboard denied by default".into(),
        });
    } else {
        checks.push(PrivacyCheckItem {
            id: "device_permissions".into(),
            label: "Default-Deny Device Permissions".into(),
            status: "off".into(),
            detail: "Off — sites may prompt for camera, mic, or sensor permissions".into(),
        });
    }

    // 10. Hardware Bus API Lockdown (5 pts)
    if config.block_hardware_apis {
        score = score.saturating_add(5);
        let needs_restart = config.block_hardware_apis != startup_flags.block_hardware_apis;
        checks.push(PrivacyCheckItem {
            id: "hardware_apis".into(),
            label: "Hardware Bus API Lockdown".into(),
            status: if needs_restart { "warn".into() } else { "pass".into() },
            detail: if needs_restart {
                "JS hardware API guards active; restart required for Chromium feature flags".into()
            } else {
                "WebUSB, WebHID, WebSerial, WebBluetooth, WebNFC, WebXR, and Battery APIs locked down".into()
            },
        });
    } else {
        checks.push(PrivacyCheckItem {
            id: "hardware_apis".into(),
            label: "Hardware Bus API Lockdown".into(),
            status: "off".into(),
            detail: "Off — hardware bus APIs follow default browser policy".into(),
        });
    }

    // 11. Hardware Fingerprint Spoofing (10 pts)
    if config.fingerprint_protection {
        score = score.saturating_add(10);
        checks.push(PrivacyCheckItem {
            id: "fingerprint".into(),
            label: "Hardware Fingerprint Spoofing".into(),
            status: "pass".into(),
            detail: "Canvas/Audio noise, WebGL renderer masking, and hardware concurrency clamping active".into(),
        });
    } else {
        checks.push(PrivacyCheckItem {
            id: "fingerprint".into(),
            label: "Hardware Fingerprint Spoofing".into(),
            status: "off".into(),
            detail: "Disabled — sites can read raw Canvas/Audio/WebGL/hardware signals".into(),
        });
    }

    let grade = match score {
        90..=100 => "A+",
        80..=89 => "A",
        65..=79 => "B",
        45..=64 => "C",
        _ => "D",
    }
    .to_string();

    PrivacyReport {
        score,
        grade,
        adblock_rules,
        blocked_session_total,
        restart_required,
        active_dns_mode: startup_flags.dns_mode.clone(),
        active_dns_endpoint: startup_flags.dns_endpoint.clone(),
        config: config.clone(),
        checks,
        dns_probe,
    }
}

/// Encodes an RFC 1035 / RFC 8484 DNS wire-format `A` (IN) query packet for `domain`.
pub fn build_doh_dns_query(domain: &str) -> Vec<u8> {
    let mut packet = Vec::with_capacity(64);
    // Header (12 bytes): ID=0 (RFC 8484), Flags=0x0100 (RD=1), QDCOUNT=1, AN/NS/AR=0
    packet.extend_from_slice(&[
        0x00, 0x00, // ID
        0x01, 0x00, // Flags: standard query, recursion desired
        0x00, 0x01, // QDCOUNT = 1
        0x00, 0x00, // ANCOUNT = 0
        0x00, 0x00, // NSCOUNT = 0
        0x00, 0x00, // ARCOUNT = 0
    ]);

    for label in domain.trim().trim_end_matches('.').split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            continue;
        }
        packet.push(bytes.len() as u8);
        packet.extend_from_slice(bytes);
    }
    packet.push(0x00); // Root label terminator

    // QTYPE = A (1), QCLASS = IN (1)
    packet.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
    packet
}

/// Parses an RFC 1035 / RFC 8484 DNS response packet and returns `ANCOUNT` if valid NOERROR response.
pub fn parse_doh_dns_answer_count(packet: &[u8]) -> Option<u16> {
    if packet.len() < 12 {
        return None;
    }
    let is_response = (packet[2] & 0x80) != 0;
    let rcode = packet[3] & 0x0F;
    if !is_response || rcode != 0 {
        return None;
    }
    Some(u16::from_be_bytes([packet[6], packet[7]]))
}

/// Sends a real RFC 8484 `POST application/dns-message` query for `example.com` and measures RTT.
pub async fn probe_doh_endpoint(client: &reqwest::Client, url: &str) -> DnsProbeResult {
    let query = build_doh_dns_query("example.com");
    let started = Instant::now();

    let resp_result = client
        .post(url)
        .header("content-type", "application/dns-message")
        .header("accept", "application/dns-message")
        .timeout(Duration::from_secs(5))
        .body(query)
        .send()
        .await;

    let elapsed_ms = started.elapsed().as_millis() as u64;

    let resp = match resp_result {
        Ok(r) => r,
        Err(e) => {
            return DnsProbeResult {
                mode: "doh".to_string(),
                endpoint: Some(url.to_string()),
                ok: false,
                latency_ms: Some(elapsed_ms),
                answer_count: None,
                detail: format!("DoH request failed: {e}"),
            };
        }
    };

    let status = resp.status();
    if !status.is_success() {
        return DnsProbeResult {
            mode: "doh".to_string(),
            endpoint: Some(url.to_string()),
            ok: false,
            latency_ms: Some(elapsed_ms),
            answer_count: None,
            detail: format!("DoH endpoint returned HTTP {}", status.as_u16()),
        };
    }

    match resp.bytes().await {
        Ok(bytes) => match parse_doh_dns_answer_count(&bytes) {
            Some(count) => DnsProbeResult {
                mode: "doh".to_string(),
                endpoint: Some(url.to_string()),
                ok: true,
                latency_ms: Some(elapsed_ms),
                answer_count: Some(count),
                detail: format!("Resolved example.com ({count} A record(s)) in {elapsed_ms} ms"),
            },
            None => DnsProbeResult {
                mode: "doh".to_string(),
                endpoint: Some(url.to_string()),
                ok: false,
                latency_ms: Some(elapsed_ms),
                answer_count: None,
                detail: "DoH endpoint returned an invalid or non-NOERROR DNS message".to_string(),
            },
        },
        Err(e) => DnsProbeResult {
            mode: "doh".to_string(),
            endpoint: Some(url.to_string()),
            ok: false,
            latency_ms: Some(elapsed_ms),
            answer_count: None,
            detail: format!("Failed to read DoH response body: {e}"),
        },
    }
}
