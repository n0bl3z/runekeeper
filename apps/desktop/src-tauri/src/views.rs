//! Ответы команд. Их типы в TypeScript — `src/lib/api/tauri.ts`.
use er_core::{Dependency, Error, Issue, Severity};
use er_launch::{Action, Check, ProxyReport, SessionPlan};
use er_storage::{Closing, ProfileView, SessionStatus};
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
    /// Сессии, которые завершило восстановление при старте.
    pub finished: Vec<SessionView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub library_path: String,
    pub engine_version: Option<String>,
    pub backup_limit: usize,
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
    pub runner: Option<String>,
    pub plain_wine: bool,
    pub prefix: Option<String>,
    pub proton: Option<crate::proton::OptionView>,
    pub unavailable: std::collections::HashMap<Uuid, String>,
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
    /// Обычный мод установлен из папки, а не из архива.
    pub folder: bool,
    pub installed_at: i64,
    pub compatibility: &'static str,
    pub dependencies: Vec<Dependency>,
    /// Установлена мастером большого мода: состав и настройки хранит профиль.
    pub managed: bool,
    pub addon_target: Option<TargetView>,
}

/// Для какой основы и каких её версий сделано дополнение.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetView {
    pub mod_id: Uuid,
    pub version_ids: Vec<Uuid>,
}

impl From<er_core::AddonTarget> for TargetView {
    fn from(target: er_core::AddonTarget) -> Self {
        Self {
            mod_id: target.mod_id,
            version_ids: target.version_ids,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModView {
    pub id: Uuid,
    pub name: String,
    pub author: Option<String>,
    pub source: &'static str,
    /// Назначение: `ContentKind`.
    pub kind: &'static str,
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
    /// Первые файлы или подробности, всего их `file_count`.
    pub files: Vec<String>,
    pub message: &'static str,
    pub fix: &'static str,
    /// Какие кнопки предложить.
    pub actions: Vec<Action>,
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
        actions: Check::from(issue.clone()).actions,
        id: format!("{}:{i}", issue.error.code),
        code: issue.error.code,
        severity: severity(issue.error.severity),
        mod_ids: issue.mod_ids,
        subject: issue.error.detail,
        file_count: issue.files.len(),
        files: issue.files.into_iter().take(20).collect(),
        message: issue.error.message,
        fix: issue.error.fix,
    };
    // Сначала то, что мешает запуску.
    let mut list: Vec<_> = list.into_iter().collect();
    list.sort_by_key(|issue| std::cmp::Reverse(issue.error.severity as u8));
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
    pub format: er_providers::ArchiveFormat,
    /// Папки источника: сначала найденные корни, затем остальные.
    pub package_roots: Vec<String>,
    pub native_roots: Vec<String>,
    /// `None` — папки выбирает пользователь.
    pub recommended: Option<er_providers::LayoutChoice>,
    /// Моды, уже установленные из этого архива.
    pub installed: Vec<InstalledView>,
    /// Файлы, которые по умолчанию не ставятся: журналы, копии, дампы, чужие загрузчики.
    pub optional: Vec<er_providers::FileHint>,
    /// Как разделить папку на отдельные моды.
    pub split: Option<er_providers::Split>,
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
    /// Не больше `MAX_FILES` каждого вида, всего их `counts`.
    pub items: Vec<PlanItemView>,
    pub counts: std::collections::BTreeMap<&'static str, usize>,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedModsView {
    pub mods: Vec<ImportedView>,
    /// Моды в библиотеке, но профиль не изменился: он меняется одной записью.
    pub profile_error: Option<er_core::Error>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineView {
    /// Номер задачи для хода и отмены установки.
    pub id: Uuid,
    pub version: &'static str,
    /// Установка из приложения работает на этой системе.
    pub supported: bool,
    pub installed: bool,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub folder: String,
}

#[derive(Serialize)]
pub struct PreflightView {
    pub checks: Vec<IssueView>,
    /// `None` — запускать нельзя. Содержит локальные пути, только для окна.
    pub plan: Option<SessionPlan>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub installation_id: Uuid,
    pub status: SessionStatus,
    pub started_at: i64,
    pub error_code: Option<String>,
    /// Закрытие игры: просьба, отсчёт у зависшей или отказ от него.
    pub closing: Option<Closing>,
    /// Сессия не завершена, и за ней никто не следит.
    pub needs_recovery: bool,
    pub proxy_files: Vec<String>,
    /// Что с папкой игры. Только у сессии, которой нужно восстановление.
    pub proxy: Option<ProxyReport>,
}

#[derive(Serialize)]
pub struct RecoveryView {
    pub finished: Vec<SessionView>,
    pub issues: Vec<IssueView>,
}

/// Строка журнала: состояние сессии или вывод ME3.
#[derive(Debug, Serialize)]
pub struct LogLine {
    pub time: Option<i64>,
    pub status: Option<String>,
    pub code: Option<String>,
    pub text: Option<String>,
}

/// Наблюдения за игрой, отдельно от кода возврата ME3 или оболочки.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExitView {
    pub early: bool,
    pub exception: Option<String>,
    pub launcher_exit: Option<i32>,
    /// None у старого журнала без списка на момент запуска.
    pub loaders: Option<Vec<String>>,
    pub recent: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct LogView {
    pub exit: Option<ExitView>,
    pub session: SessionView,
    /// Последние строки, всего их `total`.
    pub lines: Vec<LogLine>,
    pub total: usize,
}

/// `id` — обезличенная ссылка из `er-launch`. Имени папки и SteamID здесь нет.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub id: String,
    pub modified_at: Option<i64>,
    pub has_own_save: bool,
    pub has_vanilla_save: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsView {
    pub accounts: Vec<AccountView>,
    /// Выбор при прошлом запуске этого профиля.
    pub last_used: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupView {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub profile_name: String,
    /// Профиль копии удалён.
    pub orphaned: bool,
    /// Копия обычного сохранения, а не сохранения с модами.
    pub vanilla: bool,
    pub created_at: i64,
    pub size_bytes: u64,
    pub pinned: bool,
    pub label: Option<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionView {
    pub ids: Vec<Uuid>,
    pub size_bytes: u64,
}
