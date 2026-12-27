use serde_json::{Value, json};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("невалидный JSON")
}

#[test]
fn window_is_titled_runekeeper_and_gets_no_permissions() {
    let config = parse(include_str!("../tauri.conf.json"));
    assert_eq!(config["app"]["windows"][0]["title"], "Runekeeper");
    assert!(config["app"]["security"]["csp"].is_string());

    // Tauri подхватывает все файлы из capabilities/, поэтому проверяется вся папка.
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities");
    let mut files = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let capability = parse(&std::fs::read_to_string(entry.unwrap().path()).unwrap());
        assert_eq!(capability["permissions"], json!([]));
        files += 1;
    }
    assert!(files > 0);
}
