use serde_json::{Value, json};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("невалидный JSON")
}

#[test]
fn window_is_titled_runekeeper_and_gets_only_title_bar_and_event_permissions() {
    let config = parse(include_str!("../tauri.conf.json"));
    assert_eq!(config["app"]["windows"][0]["title"], "Runekeeper");
    assert!(config["app"]["security"]["csp"].is_string());

    // Tauri подхватывает все файлы из capabilities/, поэтому проверяется вся папка.
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities");
    let mut files = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let capability = parse(&std::fs::read_to_string(entry.unwrap().path()).unwrap());
        assert_eq!(
            capability["permissions"],
            json!([
                "core:window:allow-minimize",
                "core:window:allow-toggle-maximize",
                "core:window:allow-internal-toggle-maximize",
                "core:window:allow-close",
                "core:window:allow-start-dragging",
                "core:event:allow-listen",
                "core:event:allow-unlisten"
            ])
        );
        files += 1;
    }
    assert!(files > 0);
}
