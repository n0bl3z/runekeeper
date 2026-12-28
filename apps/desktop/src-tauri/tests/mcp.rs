//! `runekeeper mcp` как его запускает клиент: без дисплея, протокол построчно через stdin и stdout.
#![cfg(target_os = "linux")]
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
};

use serde_json::{Value, json};

/// Отправляет запросы и возвращает ответы. Всё, что сервер пишет в stdout, должно быть JSON.
fn talk(home: &Path, requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_runekeeper"))
        .arg("mcp")
        .env_clear()
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut answers = Vec::new();
    for request in requests {
        writeln!(input, "{request}").unwrap();
        if request.get("id").is_some() {
            let line = lines.next().unwrap().unwrap();
            let answer: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(answer["id"], request["id"]);
            answers.push(answer);
        }
    }
    // Клиент закрыл поток: сервер завершается сам.
    drop(input);
    assert!(child.wait().unwrap().success());
    assert!(lines.next().is_none());
    answers
}

#[test]
fn binary_speaks_the_protocol_without_a_window() {
    let home = tempfile::tempdir().unwrap();
    let start = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" } } });
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let call = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": { "name": "overview", "arguments": {} } });
    let requests = [start, ready, list, call];

    let answers = talk(home.path(), &requests);
    assert_eq!(answers[0]["result"]["serverInfo"]["name"], "runekeeper");
    let tools = answers[1]["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "execute_plan"));
    let result = &answers[2]["result"];
    assert_eq!(result["isError"], true);
    assert_eq!(result["structuredContent"]["code"], "AGENT_ACCESS_OFF");
    // Пока доступ закрыт, сервер ничего не создаёт.
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);

    let config = home.path().join(".config/runekeeper");
    fs::create_dir_all(&config).unwrap();
    let settings = json!({ "schema_version": 1, "active_profile": null,
        "agent": { "enabled": true, "level": "read", "consent": false } });
    fs::write(config.join("settings.json"), settings.to_string()).unwrap();
    let answers = talk(home.path(), &requests);
    let result = &answers[2]["result"];
    assert_eq!(result["isError"], false, "{result}");
    assert_eq!(result["structuredContent"]["profiles"], json!([]));
}
