//! The shell's configuration is part of the requirement (identifier, product name, window title,
//! minimum size, how the UI is served), so it is pinned here rather than left to review.

use std::path::PathBuf;

use serde_json::Value;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn json(relative: &str) -> Value {
    let path = manifest_dir().join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{} is not valid JSON: {error}", path.display()))
}

fn config() -> Value {
    json("tauri.conf.json")
}

#[test]
fn the_bundle_identifies_openply() {
    let config = config();
    assert_eq!(config["identifier"], "org.openply.app");
    assert_eq!(config["productName"], "OpenPly");
    assert_eq!(config["version"], "0.2.0-rc.1");
    assert_eq!(config["bundle"]["active"], true);
}

#[test]
fn the_window_is_the_documented_one() {
    let config = config();
    let window = &config["app"]["windows"][0];
    assert_eq!(window["label"], "main");
    assert_eq!(window["title"], "OpenPly");
    assert_eq!(window["minWidth"], 360);
    assert_eq!(window["minHeight"], 560);
    assert_eq!(window["resizable"], true);
    assert!(
        window["width"].as_u64().unwrap_or(0) >= 360,
        "the default window must not start below the minimum"
    );
    assert!(window["height"].as_u64().unwrap_or(0) >= 560);
}

/// WebView2 swallows file drops into the shell unless the window opts out, and the Import screen
/// takes drops in the DOM. The default (true) would make drag-and-drop silently do nothing.
#[test]
fn the_window_leaves_file_drops_to_the_page() {
    let config = config();
    let window = &config["app"]["windows"][0];
    assert_eq!(window["dragDropEnabled"], serde_json::json!(false));
}

#[test]
fn the_ui_is_served_from_the_vite_project() {
    let config = config();
    let build = &config["build"];
    assert_eq!(build["devUrl"], "http://localhost:5173");
    assert_eq!(build["frontendDist"], "../ui/dist");
    for command in ["beforeDevCommand", "beforeBuildCommand"] {
        let text = build[command].as_str().unwrap_or_default();
        assert!(
            text.contains("ui"),
            "{command} must run npm in the UI project, got {text:?}"
        );
        assert!(text.contains("npm"), "{command} must use npm, got {text:?}");
    }
    // The embedded asset directory exists in a checkout that has built the UI.
    let dist = manifest_dir().join("../ui/dist");
    if dist.is_dir() {
        assert!(
            dist.join("index.html").is_file(),
            "the UI build must produce index.html"
        );
    }
}

#[test]
fn the_main_window_has_least_privilege_capabilities() {
    let capability = json("capabilities/default.json");
    assert_eq!(capability["windows"], serde_json::json!(["main"]));
    let permissions: Vec<String> = capability["permissions"]
        .as_array()
        .expect("permissions must be a list")
        .iter()
        .map(|value| value.as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(
        permissions,
        vec![
            "core:event:allow-listen".to_string(),
            "core:event:allow-unlisten".to_string(),
        ],
        "keep capabilities scoped to event subscription only (no broad core:default or raw deep-link read)"
    );
}

#[test]
fn the_deep_link_plugin_knows_the_openply_scheme() {
    // The plugin only forwards a CLI deep link whose scheme is declared in the configuration, so a
    // runtime-only registration would silently drop `openply://` clicks on a running app.
    let config = config();
    assert_eq!(
        config["plugins"]["deep-link"]["desktop"]["schemes"],
        serde_json::json!(["openply"])
    );
}

#[test]
fn the_icon_files_the_config_names_exist() {
    let config = config();
    let icons = config["bundle"]["icon"]
        .as_array()
        .expect("bundle.icon must be a list");
    let names: Vec<&str> = icons
        .iter()
        .map(|icon| icon.as_str().expect("icon paths are strings"))
        .collect();
    for required in [
        "icons/32x32.png",
        "icons/128x128.png",
        "icons/128x128@2x.png",
        "icons/icon.icns",
        "icons/icon.ico",
        "icons/icon.png",
    ] {
        assert!(
            names.contains(&required),
            "bundle.icon is missing standard desktop icon {required}: {names:?}"
        );
    }
    let dir = manifest_dir();
    for icon in names {
        let path = dir.join(icon);
        assert!(path.is_file(), "missing icon {}", path.display());
    }
}

/// The CSP closes the injection sinks the app never uses (plugins, iframes, `<base>`, form posts)
/// and does not allow the asset protocol, which the shell does not enable.
#[test]
fn the_csp_closes_unused_sinks() {
    let config = config();
    assert_eq!(config["app"]["withGlobalTauri"], serde_json::json!(false));
    let csp = config["app"]["security"]["csp"].as_str().unwrap();
    for directive in [
        "frame-src 'none'",
        "object-src 'none'",
        "base-uri 'self'",
        "form-action 'none'",
    ] {
        assert!(csp.contains(directive), "missing {directive}: {csp}");
    }
    assert!(!csp.contains("asset:"), "{csp}");
    assert!(!csp.contains(" 'unsafe-eval'"), "{csp}");
    assert!(!csp.contains("script-src 'self' 'unsafe-inline'"), "{csp}");
}

/// The installers carry the licence and the third-party notices.
#[test]
fn the_bundle_ships_the_licence_and_notices() {
    let config = config();
    let resources = config["bundle"]["resources"].as_object().unwrap();
    for (source, target) in resources {
        assert!(
            manifest_dir().join(source).is_file(),
            "bundled resource {source} is missing"
        );
        assert!(target.as_str().is_some());
    }
    let targets: Vec<&str> = resources.values().filter_map(|v| v.as_str()).collect();
    assert!(targets.contains(&"LICENSE"));
    assert!(targets.contains(&"THIRD_PARTY_NOTICES.md"));
}
