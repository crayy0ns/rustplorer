use rustplorer::config::AppConfig;
use rustplorer::core::omnibox::{autocomplete, parse_input, AutocompleteKind, OmniboxResolution};
use rustplorer::core::tabs::TabState;
use rustplorer::storage::db::Database;

#[test]
fn test_parse_input_rejects_code_filenames_and_versions_as_domains() {
    let cfg = AppConfig::default();
    let non_domains = [
        "main.rs",
        "node.js",
        "app.py",
        "index.html",
        "config.toml",
        "README.md",
        "foo.txt",
        "style.css",
        "data.json",
        "v1.2",
        "v2.10",
        "test.cpp",
        "archive.zip",
        "addon.xpi",
    ];

    for input in non_domains {
        match parse_input(input, &cfg) {
            OmniboxResolution::Search { query, .. } => {
                assert_eq!(query, input, "expected search query for {input}");
            }
            other => panic!("expected Search for file/version `{input}`, got {other:?}"),
        }
    }
}

#[test]
fn test_parse_input_keeps_real_domains_ips_and_shortcuts() {
    let cfg = AppConfig::default();

    for domain in ["docs.rs", "crates.io", "github.com", "example.org"] {
        assert_eq!(
            parse_input(domain, &cfg),
            OmniboxResolution::Url {
                url: format!("https://{domain}"),
                upgraded_https: false,
            },
            "expected https URL for {domain}"
        );
    }

    assert_eq!(
        parse_input("localhost:8080", &cfg),
        OmniboxResolution::Url {
            url: "http://localhost:8080".into(),
            upgraded_https: false,
        }
    );
    assert_eq!(
        parse_input("192.168.1.1", &cfg),
        OmniboxResolution::Url {
            url: "http://192.168.1.1".into(),
            upgraded_https: false,
        }
    );
    assert_eq!(
        parse_input("127.0.0.1", &cfg),
        OmniboxResolution::Url {
            url: "http://127.0.0.1".into(),
            upgraded_https: false,
        }
    );

    // Explicit scheme, www., or path slash still resolves as URL
    assert_eq!(
        parse_input("https://main.rs", &cfg),
        OmniboxResolution::Url {
            url: "https://main.rs".into(),
            upgraded_https: false,
        }
    );
    assert_eq!(
        parse_input("www.node.js", &cfg),
        OmniboxResolution::Url {
            url: "https://www.node.js".into(),
            upgraded_https: false,
        }
    );

    // @yt shortcut
    match parse_input("@yt rust", &cfg) {
        OmniboxResolution::Search {
            engine_name,
            query,
            url,
        } => {
            assert_eq!(engine_name, "YouTube");
            assert_eq!(query, "rust");
            assert!(url.contains("youtube.com") && url.contains("rust"));
        }
        other => panic!("expected Search for `@yt rust`, got {other:?}"),
    }
}

#[test]
fn test_autocomplete_includes_about_pages() {
    let cfg = AppConfig::default();

    let res_about = autocomplete("about:", &cfg, &[], &[], &[], 12);
    assert!(res_about.iter().any(|i| i.url == "about:addons"));
    assert!(res_about.iter().any(|i| i.url == "about:settings"));
    assert!(res_about.iter().any(|i| i.url == "about:privacy"));

    let res_addons = autocomplete("about:addons", &cfg, &[], &[], &[], 8);
    assert_eq!(
        res_addons.first().map(|i| i.url.as_str()),
        Some("about:addons")
    );

    let res_settings = autocomplete("settings", &cfg, &[], &[], &[], 8);
    assert!(res_settings.iter().any(|i| i.url == "about:settings"));

    let res_privacy = autocomplete("privacy", &cfg, &[], &[], &[], 8);
    assert!(res_privacy.iter().any(|i| i.url == "about:privacy"));
}

#[test]
fn test_autocomplete_search_ranking_and_short_query_noise_filter() {
    let cfg = AppConfig::default();
    let db = Database::open_in_memory().unwrap();
    let bm = db
        .upsert_bookmark(
            "Rust Book",
            "https://doc.rust-lang.org/book/",
            "Bookmarks Toolbar",
            "rust",
        )
        .unwrap();
    // Spread-out characters so "xyz" won't match and "rbk" is a weak subsequence (< 220)
    let noisy_bm = db
        .upsert_bookmark(
            "Random Very Long Bookmark Title With K",
            "https://example.com/some/very/long/path/to/keep",
            "Other",
            "",
        )
        .unwrap();
    db.record_history_visit("https://crates.io/crates/tokio", "tokio - crates.io", "")
        .unwrap();
    let hist = db.list_history(None, 20).unwrap();

    let mut open_tab = TabState::new("https://docs.rs/".into(), None);
    open_tab.title = "Docs.rs".into();

    // No exact/prefix bookmark or open-tab match -> primary Search item at top
    let search_first = autocomplete(
        "main.rs",
        &cfg,
        std::slice::from_ref(&open_tab),
        std::slice::from_ref(&bm),
        &hist,
        8,
    );
    assert_eq!(
        search_first.first().map(|i| i.kind),
        Some(AutocompleteKind::Search)
    );

    // Prefix bookmark match ("rust" -> "Rust Book") -> bookmark ranks above Search
    let nav_first = autocomplete("rust", &cfg, &[open_tab], &[bm], &hist, 8);
    assert_ne!(
        nav_first.first().map(|i| i.kind),
        Some(AutocompleteKind::Search)
    );

    // Short query ("rbk") filters out weak subsequence-only matches
    let short_res = autocomplete("rbk", &cfg, &[], &[noisy_bm], &[], 8);
    assert!(
        !short_res
            .iter()
            .any(|i| i.kind == AutocompleteKind::Bookmark),
        "weak subsequence match should be filtered for len <= 3"
    );
}
