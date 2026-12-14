use rustplorer::browser::webview_host::{sanitize_cross_origin_referer, startup_browser_args};
use rustplorer::config::{AppConfig, PrivacyConfig};
use rustplorer::core::adblock::AdBlocker;
use rustplorer::core::privacy_check::{
    compute_privacy_report, is_valid_custom_doh_url, StartupEngineFlags,
};

#[test]
fn test_privacy_config_defaults_and_backward_compatible_toml() {
    let defaults = PrivacyConfig::default();
    assert!(defaults.adblock_enabled);
    assert!(!defaults.https_only);
    assert!(defaults.do_not_track);
    assert!(!defaults.clear_on_exit);
    assert!(defaults.block_webrtc_ip_leak);
    assert!(defaults.fingerprint_protection);
    assert!(!defaults.block_third_party_cookies);
    assert!(defaults.strip_cross_origin_referrer);
    assert!(defaults.block_hardware_apis);
    assert!(defaults.block_device_permissions);
    assert!(defaults.strict_tracking_prevention);

    // Legacy TOML missing the 4 new hardware/connection fields
    let legacy_toml = r#"
[privacy]
adblock_enabled = true
https_only = true
do_not_track = false
clear_on_exit = false
dns_mode = "doh"
dns_provider = "quad9"
block_webrtc_ip_leak = true
fingerprint_protection = true
block_third_party_cookies = true
"#;
    let parsed: AppConfig = toml::from_str(legacy_toml).expect("legacy toml should parse");
    assert!(parsed.privacy.strip_cross_origin_referrer);
    assert!(parsed.privacy.block_hardware_apis);
    assert!(parsed.privacy.block_device_permissions);
    assert!(parsed.privacy.strict_tracking_prevention);
    assert_eq!(parsed.privacy.dns_mode, "doh");
    assert_eq!(parsed.privacy.dns_provider, "quad9");

    // Roundtrip with all 4 new fields explicitly set to false
    let custom_toml = r#"
[privacy]
strip_cross_origin_referrer = false
block_hardware_apis = false
block_device_permissions = false
strict_tracking_prevention = false
"#;
    let custom: AppConfig = toml::from_str(custom_toml).expect("custom toml should parse");
    assert!(!custom.privacy.strip_cross_origin_referrer);
    assert!(!custom.privacy.block_hardware_apis);
    assert!(!custom.privacy.block_device_permissions);
    assert!(!custom.privacy.strict_tracking_prevention);
}

#[test]
fn test_is_valid_custom_doh_url() {
    assert!(is_valid_custom_doh_url("https://dns.example.com/dns-query"));
    assert!(is_valid_custom_doh_url("https://1.1.1.1/dns-query"));
    assert!(is_valid_custom_doh_url("https://dns.quad9.net:443/dns-query"));

    // Reject non-HTTPS, local/private hosts, whitespace, quotes, control chars, credentials
    assert!(!is_valid_custom_doh_url(""));
    assert!(!is_valid_custom_doh_url("http://dns.example.com/dns-query"));
    assert!(!is_valid_custom_doh_url("https://localhost/dns-query"));
    assert!(!is_valid_custom_doh_url("https://sub.localhost/dns-query"));
    assert!(!is_valid_custom_doh_url("https://mybox.local/dns-query"));
    assert!(!is_valid_custom_doh_url("https://127.0.0.1/dns-query"));
    assert!(!is_valid_custom_doh_url("https://192.168.1.1/dns-query"));
    assert!(!is_valid_custom_doh_url("https://10.0.0.1/dns-query"));
    assert!(!is_valid_custom_doh_url("https://[::1]/dns-query"));
    assert!(!is_valid_custom_doh_url("https://dns.example.com/dns query"));
    assert!(!is_valid_custom_doh_url("https://dns.example.com/\"dns-query\""));
    assert!(!is_valid_custom_doh_url("https://dns.example.com/'dns-query'"));
    assert!(!is_valid_custom_doh_url("https://dns.example.com/\ndns-query"));
    assert!(!is_valid_custom_doh_url("https://user:pass@dns.example.com/dns-query"));
}

#[test]
fn test_startup_browser_args_connection_and_hardware_flags() {
    let mut cfg = AppConfig::default();
    cfg.privacy.block_hardware_apis = true;
    cfg.privacy.block_webrtc_ip_leak = true;
    cfg.privacy.dns_mode = "doh".to_string();
    cfg.privacy.dns_provider = "cloudflare".to_string();

    let args = startup_browser_args(&cfg);

    for expected_flag in [
        "--disable-background-networking",
        "--disable-client-side-phishing-detection",
        "--disable-default-apps",
        "--metrics-recording-only",
        "--no-first-run",
        "--no-default-browser-check",
        "--dns-prefetch-disable",
        "--disable-preconnect",
        "AutofillServerCommunication",
        "NetworkTimeServiceQuerying",
        "OptimizationGuideModelDownloading",
        "MediaFeeds",
        "SafeBrowsingEnhancedProtection",
        "WebBluetooth",
        "WebUSB",
        "WebSerial",
        "WebHID",
        "WebOTP",
        "IdleDetection",
        "GenericSensorExtraClasses",
        "ComputePressure",
        "LocalFontAccess",
        "DirectSockets",
        "KeyboardLock",
        "WebNFC",
        "WebXR",
        "--disable-usb-keyboard-detect",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
    ] {
        assert!(
            args.contains(expected_flag),
            "startup_browser_args missing expected flag/feature: {expected_flag}\nargs: {args}"
        );
    }
}

#[test]
fn test_compute_privacy_report_connection_and_hardware_scoring() {
    let all_on = PrivacyConfig {
        adblock_enabled: true,
        https_only: true,
        do_not_track: true,
        clear_on_exit: true,
        dns_mode: "doh".to_string(),
        dns_provider: "cloudflare".to_string(),
        dns_custom_url: String::new(),
        block_webrtc_ip_leak: true,
        fingerprint_protection: true,
        block_third_party_cookies: true,
        strip_cross_origin_referrer: true,
        block_hardware_apis: true,
        block_device_permissions: true,
        strict_tracking_prevention: true,
    };
    let startup_on = StartupEngineFlags::from_config(&all_on);
    let report_max = compute_privacy_report(&all_on, &startup_on, 80, 12, None);
    assert_eq!(report_max.score, 100);
    assert_eq!(report_max.grade, "A+");
    assert!(!report_max.restart_required);

    let check_ids: Vec<&str> = report_max.checks.iter().map(|c| c.id.as_str()).collect();
    for expected_id in [
        "adblock",
        "dns",
        "https_only",
        "webrtc",
        "gpc_dnt",
        "cookies",
        "telemetry",
        "clear_on_exit",
        "device_permissions",
        "hardware_apis",
        "fingerprint",
    ] {
        assert!(
            check_ids.contains(&expected_id),
            "missing check id {expected_id} in {check_ids:?}"
        );
    }

    // Changing hardware APIs or strict tracking prevention triggers restart_required
    let mut hw_changed = all_on.clone();
    hw_changed.block_hardware_apis = false;
    assert!(compute_privacy_report(&hw_changed, &startup_on, 80, 12, None).restart_required);

    let mut tp_changed = all_on.clone();
    tp_changed.strict_tracking_prevention = false;
    assert!(compute_privacy_report(&tp_changed, &startup_on, 80, 12, None).restart_required);

    // All-off scores 0 (D)
    let all_off = PrivacyConfig {
        adblock_enabled: false,
        https_only: false,
        do_not_track: false,
        clear_on_exit: false,
        dns_mode: "system".to_string(),
        dns_provider: "cloudflare".to_string(),
        dns_custom_url: String::new(),
        block_webrtc_ip_leak: false,
        fingerprint_protection: false,
        block_third_party_cookies: false,
        strip_cross_origin_referrer: false,
        block_hardware_apis: false,
        block_device_permissions: false,
        strict_tracking_prevention: false,
    };
    let startup_off = StartupEngineFlags::from_config(&all_off);
    let report_min = compute_privacy_report(&all_off, &startup_off, 0, 0, None);
    assert_eq!(report_min.score, 0);
    assert_eq!(report_min.grade, "D");
    assert!(!report_min.restart_required);
}

#[test]
fn test_sanitize_cross_origin_referer() {
    // Same-origin preserved
    assert_eq!(
        sanitize_cross_origin_referer(
            "https://example.com/articles/123?q=secret",
            "https://example.com/api/data",
            false
        ),
        Some("https://example.com/articles/123?q=secret".to_string())
    );
    assert_eq!(
        sanitize_cross_origin_referer(
            "https://example.com/articles/123?q=secret",
            "https://example.com/other",
            true
        ),
        Some("https://example.com/articles/123?q=secret".to_string())
    );

    // Cross-origin subresource stripped
    assert_eq!(
        sanitize_cross_origin_referer(
            "https://example.com/articles/123?q=secret",
            "https://cdn.other.org/script.js",
            false
        ),
        None
    );

    // Cross-origin document navigation trimmed to origin
    assert_eq!(
        sanitize_cross_origin_referer(
            "https://example.com:8443/articles/123?q=secret",
            "https://other.org/landing",
            true
        ),
        Some("https://example.com:8443/".to_string())
    );

    // Invalid or opaque referer stripped
    assert_eq!(
        sanitize_cross_origin_referer("not-a-url", "https://other.org/", true),
        None
    );
    assert_eq!(
        sanitize_cross_origin_referer("data:text/html,hi", "https://other.org/", true),
        None
    );
}

#[test]
fn test_adblock_subresource_and_first_party_safety() {
    let ab = AdBlocker::new();

    // Third-party trackers blocked on normal sites
    assert!(ab.should_block(
        "https://www.google-analytics.com/analytics.js",
        "example.com",
        false
    ));
    assert!(ab.should_block(
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        "example.com",
        false
    ));

    // First-party / internal / inline schemes never blocked
    assert!(!ab.should_block("https://sentry.io/welcome", "sentry.io", false));
    assert!(!ab.should_block("https://sentry.io/assets/app.js", "www.sentry.io", false));
    assert!(!ab.should_block("data:text/plain,hello", "example.com", false));
    assert!(!ab.should_block("blob:https://example.com/1234", "example.com", false));
    assert!(!ab.should_block("about:privacy", "", false));
    assert!(!ab.should_block("rustplorer://chrome/index.html", "", false));
}
