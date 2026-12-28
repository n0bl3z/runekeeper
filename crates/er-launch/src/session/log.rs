//! Журнал сессии `logs/session-<id>.jsonl` без личных данных (раздел 6.1).
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use er_core::now;
use er_storage::{SessionRecord, Workspace};
use serde_json::{Value, json};

/// Сколько последних журналов хранить.
const KEEP: usize = 20;
/// Конец вывода ME3, который попадает в журнал.
const MAX_OUTPUT: u64 = 1024 * 1024;

/// Заменяет известные личные части текста метками.
#[derive(Clone, Default)]
pub(super) struct Redactor(Vec<(String, String)>);

impl Redactor {
    pub fn hide(&mut self, secret: &str, label: &str) {
        // Короткие имена вроде `a` испортили бы весь текст.
        if secret.chars().count() < 3 {
            return;
        }
        for text in [
            secret.to_owned(),
            secret.replace('/', "\\"),
            secret.replace('/', "\\\\"),
        ] {
            self.0.push((text, label.to_owned()));
        }
        // Сначала длинные пути, иначе от вложенной папки останется хвост.
        self.0
            .sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
    }

    pub fn clean(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (secret, label) in &self.0 {
            text = text.replace(secret, label);
        }
        hide_steam_ids(&text)
    }
}

/// SteamID64 — 17 цифр, начинается с 7656119.
fn hide_steam_ids(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let digits = &rest[..end];
        if end == 17 && digits.starts_with("7656119") {
            out.push_str("<steamid>");
        } else {
            out.push_str(digits);
        }
        rest = &rest[end..];
    }
    out + rest
}

pub(super) fn log_path(workspace: &Workspace, session: &SessionRecord) -> PathBuf {
    let logs = workspace.locations().data.join("logs");
    logs.join(format!("session-{}.jsonl", session.id))
}

/// Вывод ME3 до обезличивания. Пишется прямо в файл: канал оборвался бы вместе с лаунчером
/// и мог бы уронить игру.
pub(super) fn raw_path(workspace: &Workspace, session: &SessionRecord) -> PathBuf {
    let journal = workspace.locations().data.join("transactions");
    journal.join(session.id.to_string()).join("me3.log")
}

pub(super) fn create_raw(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Журнал вспомогательный: ошибка записи не должна прерывать сессию с работающей игрой.
fn append(path: &Path, lines: &[Value]) {
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let done = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    if let Err(e) = done {
        tracing::warn!(error = %e.kind(), "не удалось записать журнал сессии");
    }
}

pub(super) fn state(workspace: &Workspace, session: &SessionRecord) {
    tracing::info!(
        session_id = %session.id,
        profile_id = %session.profile_id,
        installation_id = %session.installation_id,
        status = session.status.as_str(),
        error_code = session.error_code.as_deref(),
        exit_code = session.exit_code,
        "состояние сессии"
    );
    let line = json!({
        "time": now(),
        "event": "state",
        "session": session,
    });
    append(&log_path(workspace, session), &[line]);
}

/// Переносит обезличенный вывод ME3 в журнал и удаляет исходный файл.
pub(super) fn harvest(workspace: &Workspace, session: &SessionRecord, redactor: &Redactor) {
    let raw = raw_path(workspace, session);
    let Ok(mut file) = File::open(&raw) else {
        return;
    };
    let size = file.metadata().map_or(0, |m| m.len());
    let mut bytes = Vec::new();
    let _ = file.seek(SeekFrom::Start(size.saturating_sub(MAX_OUTPUT)));
    if file.take(MAX_OUTPUT).read_to_end(&mut bytes).is_err() {
        return;
    }
    let lines: Vec<Value> = String::from_utf8_lossy(&bytes)
        .lines()
        .map(|line| json!({"event": "me3", "line": redactor.clean(line)}))
        .collect();
    append(&log_path(workspace, session), &lines);
    let _ = fs::remove_file(&raw);
    if let Some(dir) = raw.parent() {
        let _ = fs::remove_dir(dir);
    }
}

/// Удаляет старые журналы сессий, кроме последних `KEEP`.
pub(super) fn rotate(workspace: &Workspace) {
    let mut logs: Vec<_> = fs::read_dir(workspace.locations().data.join("logs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| {
            let name = f.file_name().to_string_lossy().into_owned();
            name.starts_with("session-") && name.ends_with(".jsonl")
        })
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    logs.sort();
    for (_, path) in logs.iter().rev().skip(KEEP) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_parts_are_replaced() {
        let mut r = Redactor::default();
        r.hide("/home/igrok", "<home>");
        r.hide("/home/igrok/Игры", "<game>");
        r.hide("igrok", "<user>");
        r.hide("ab", "<x>");
        let text =
            r"Z:\home\igrok\Игры\a.dll /home/igrok/.cache C:\users\igrok 76561198000012345 123 ab";
        assert_eq!(
            r.clean(text),
            r"Z:<game>\a.dll <home>/.cache C:\users\<user> <steamid> 123 ab"
        );
    }
}
