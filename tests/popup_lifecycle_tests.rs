use rustplorer::ipc::ChromeCommand;

#[test]
fn omnibox_pick_deserializes_open_tab() -> Result<(), Box<dyn std::error::Error>> {
    let raw = r#"{
        "cmd": "omnibox_pick",
        "url": "https://example.com",
        "tab_id": "tab-42",
        "kind": "open_tab",
        "new_tab": false,
        "active": true
    }"#;
    let cmd: ChromeCommand = serde_json::from_str(raw)?;
    match cmd {
        ChromeCommand::OmniboxPick {
            url,
            tab_id,
            kind,
            new_tab,
            active,
        } => {
            assert_eq!(url, "https://example.com");
            assert_eq!(tab_id.as_deref(), Some("tab-42"));
            assert_eq!(kind, "open_tab");
            assert!(!new_tab);
            assert!(active);
        }
        other => panic!("unexpected command variant: {other:?}"),
    }
    Ok(())
}

#[test]
fn omnibox_pick_deserializes_search_shortcut() -> Result<(), Box<dyn std::error::Error>> {
    let raw = r#"{
        "cmd": "omnibox_pick",
        "url": "@ddg ",
        "kind": "search_shortcut"
    }"#;
    let cmd: ChromeCommand = serde_json::from_str(raw)?;
    match cmd {
        ChromeCommand::OmniboxPick {
            url,
            tab_id,
            kind,
            new_tab,
            active,
        } => {
            assert_eq!(url, "@ddg ");
            assert_eq!(tab_id, None);
            assert_eq!(kind, "search_shortcut");
            assert!(!new_tab);
            assert!(active);
        }
        other => panic!("unexpected command variant: {other:?}"),
    }
    Ok(())
}

#[test]
fn omnibox_pick_deserializes_history() -> Result<(), Box<dyn std::error::Error>> {
    let raw = r#"{
        "cmd": "omnibox_pick",
        "url": "https://rust-lang.org/",
        "kind": "history",
        "new_tab": true,
        "active": false
    }"#;
    let cmd: ChromeCommand = serde_json::from_str(raw)?;
    match cmd {
        ChromeCommand::OmniboxPick {
            url,
            tab_id,
            kind,
            new_tab,
            active,
        } => {
            assert_eq!(url, "https://rust-lang.org/");
            assert_eq!(tab_id, None);
            assert_eq!(kind, "history");
            assert!(new_tab);
            assert!(!active);
        }
        other => panic!("unexpected command variant: {other:?}"),
    }
    Ok(())
}

#[test]
fn omnibox_pick_deserializes_bookmark() -> Result<(), Box<dyn std::error::Error>> {
    let raw = r#"{
        "cmd": "omnibox_pick",
        "url": "https://docs.rs/",
        "kind": "bookmark"
    }"#;
    let cmd: ChromeCommand = serde_json::from_str(raw)?;
    match cmd {
        ChromeCommand::OmniboxPick {
            url,
            tab_id,
            kind,
            new_tab,
            active,
        } => {
            assert_eq!(url, "https://docs.rs/");
            assert_eq!(tab_id, None);
            assert_eq!(kind, "bookmark");
            assert!(!new_tab);
            assert!(active);
        }
        other => panic!("unexpected command variant: {other:?}"),
    }
    Ok(())
}

#[test]
fn window_rs_has_no_always_on_top_popups() {
    let window_src = include_str!("../src/browser/window.rs");
    assert!(
        !window_src.contains(".with_always_on_top(true)"),
        "src/browser/window.rs must not contain .with_always_on_top(true)"
    );
}
