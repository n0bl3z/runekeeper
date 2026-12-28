//! Ответы команд. Их типы в TypeScript — `src/lib/api/tauri.ts`.
use er_core::{Dependency, Error, Issue, Severity};
use er_storage::ProfileView;
use serde::Serialize;
use uuid::Uuid;

/// Сколько имён файлов отдаём в окно: в моде их бывают десятки тысяч.
pub const MAX_FILES: usize = 500;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub platform: &'static str,
    /// Функции из `Feature` в types.ts, которые ядро уже умеет.
    pub features: &'static [&'static str],
    /// Сколько прерванных импортов убрано при старте.
    pub recovered: usize,
    pub notices: Vec<IssueView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub library_path: String,
    pub engine_version: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallationView {
    pub id: Uuid,
    pub name: String,
    pub source: &'static str,
    pub path: String,
    /// FILEVERSION из EXE, а не номер патча в меню игры.
    pub exe_version: Option<String>,
    pub status: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryView {
    pub installations: Vec<InstallationView>,
    pub issues: Vec<IssueView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeView {
    pub id: Uuid,
    pub kind: &'static str,
    pub name: String,
    pub version: Option<String>,
    pub prefix: Option<String>,
    pub status: &'static str,
}

/// Состояние пары «установка + среда».
#[derive(Serialize)]
pub struct AssessmentView {
    pub status: &'static str,
    pub issues: Vec<IssueView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesView {
    pub profiles: Vec<ProfileView>,
    pub active_id: Option<Uuid>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionView {
    pub id: Uuid,
    pub label: String,
    pub source_file: Option<String>,
    pub installed_at: i64,
    pub compatibility: &'static str,
    pub dependencies: Vec<Dependency>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModView {
    pub id: Uuid,
    pub name: String,
    pub author: Option<String>,
    pub source: &'static str,
    /// От новых к старым, хотя бы одна.
    pub versions: Vec<VersionView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesView {
    pub paths: Vec<String>,
    pub total: usize,
    pub size_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueView {
    pub id: String,
    pub code: &'static str,
    pub severity: &'static str,
    pub mod_ids: Vec<Uuid>,
    pub subject: String,
    pub file_count: usize,
    pub message: &'static str,
    pub fix: &'static str,
}

pub const fn severity(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Blocker => "blocker",
    }
}

pub fn issues(list: impl IntoIterator<Item = Issue>) -> Vec<IssueView> {
    let view = |(i, issue): (usize, Issue)| IssueView {
        id: format!("{}:{i}", issue.error.code),
        code: issue.error.code,
        severity: severity(issue.error.severity),
        mod_ids: issue.mod_ids,
        subject: issue.error.detail,
        file_count: issue.files.len(),
        message: issue.error.message,
        fix: issue.error.fix,
    };
    list.into_iter().enumerate().map(view).collect()
}

pub fn errors(list: &[Error]) -> Vec<IssueView> {
    issues(list.iter().cloned().map(Issue::from))
}

#[derive(Debug, Serialize)]
pub struct CheckView {
    pub id: &'static str,
    pub severity: &'static str,
    pub value: Option<String>,
    pub issues: Vec<IssueView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveView {
    pub id: Uuid,
    pub suggested_name: String,
    pub size_bytes: u64,
    /// Папки архива: сначала найденные корни, затем остальные.
    pub package_roots: Vec<String>,
    pub native_roots: Vec<String>,
    /// `None` — папки выбирает пользователь.
    pub recommended: Option<er_providers::LayoutChoice>,
    /// Моды, уже установленные из этого архива.
    pub installed: Vec<InstalledView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledView {
    pub mod_id: Uuid,
    pub version: String,
}

#[derive(Debug, Serialize)]
pub struct PlanItemView {
    pub source: String,
    pub role: &'static str,
    /// Путь внутри папки версии. `None` — файл не копируется.
    pub target: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub items: Vec<PlanItemView>,
    pub total: usize,
    pub size_bytes: u64,
    pub warnings: Vec<IssueView>,
    /// Пути, общие с модами профиля. Содержимое ещё не сравнивалось.
    pub collisions: Vec<IssueView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedView {
    pub mod_id: Uuid,
    pub version_id: Uuid,
    pub already_installed: bool,
}
