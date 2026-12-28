//! Раскладка: какие файлы архива куда попадут в папке версии.
use std::collections::BTreeSet;

use er_core::{Error, FileRole, Result, Severity};
use serde::{Deserialize, Serialize};

use crate::archive::ArchiveEntry;

/// Папки данных игры. По ним узнаём корень пакета ME3.
/// `other` сюда не входит: слишком обычное имя, такой корень указывает пользователь.
const GAME_DIRS: &[&str] = &[
    "action",
    "asset",
    "chr",
    "cutscene",
    "event",
    "expression",
    "facegen",
    "font",
    "map",
    "material",
    "menu",
    "movie",
    "msg",
    "param",
    "parts",
    "script",
    "sd",
    "sfx",
    "shader",
    "sound",
];
/// Имена системных DLL, которые моды подменяют рядом с игрой. Это эвристика, а не доказательство.
const PROXY_DLLS: &[&str] = &[
    "d3d11.dll",
    "d3d12.dll",
    "d3d9.dll",
    "dinput8.dll",
    "dsound.dll",
    "dxgi.dll",
    "version.dll",
    "winhttp.dll",
    "wininet.dll",
    "winmm.dll",
    "xinput1_3.dll",
    "xinput1_4.dll",
    "xinput9_1_0.dll",
];
pub(crate) const EXECUTABLES: &[&str] = &[
    "bat", "cmd", "com", "cpl", "exe", "hta", "js", "jse", "lnk", "msi", "ps1", "psm1", "reg",
    "scr", "sh", "vbe", "vbs", "wsf",
];
const CONFIGS: &[&str] = &["cfg", "conf", "ini", "json", "toml", "xml", "yaml", "yml"];
const READMES: &[&str] = &[
    "docx", "gif", "htm", "html", "jpeg", "jpg", "md", "nfo", "pdf", "png", "rtf", "txt", "url",
    "webp",
];
const ARCHIVES: &[&str] = &["7z", "rar", "zip"];
/// Другие загрузчики модов. Только подсказка: ME3 загружает моды сам, но выбор за человеком.
const LOADERS: &[&str] = &["lua.dll", "modengine2.dll"];
const LOG_DIRS: &[&str] = &["log", "logs"];
const DUMP_DIRS: &[&str] = &["crash_dumps", "crashdumps", "dumps"];

/// Какие папки архива использовать. `""` — корень архива, `None` — такой части нет.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutChoice {
    /// Папка, в которой лежат `parts`, `regulation.bin` и другие данные игры.
    pub package_root: Option<String>,
    /// Папка с DLL. Соседние файлы сохраняют положение относительно неё.
    pub native_root: Option<String>,
    /// Какие необязательные файлы (`optional_kind`) взять. `None` — все: так установлены версии,
    /// у которых отбора ещё не было, и их состав должен восстановиться прежним.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_files: Option<BTreeSet<String>>,
    /// Ровно эти файлы: один мод из папки, где их несколько.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_files: Option<BTreeSet<String>>,
}

impl LayoutChoice {
    fn leaves_out(&self, path: &str) -> bool {
        match (&self.only_files, &self.service_files) {
            (Some(_), _) => false,
            (None, Some(taken)) => optional_kind(path).is_some() && !taken.contains(path),
            (None, None) => is_junk(path),
        }
    }

    /// Одинаковый состав записывается одинаково, иначе повторный импорт не узнает версию.
    pub(crate) fn normalize(&mut self, files: &[ArchiveEntry]) {
        let Some(taken) = &mut self.service_files else {
            return;
        };
        let optional = files.iter().filter(|f| optional_kind(&f.path).is_some());
        let optional: BTreeSet<_> = optional.map(|f| f.path.as_str()).collect();
        taken.retain(|path| optional.contains(path.as_str()));
        let all = optional.into_iter().filter(|path| !is_junk(path));
        if all.eq(taken.iter().map(String::as_str)) {
            self.service_files = None;
        }
    }
}

/// Раскладка по выбору пользователя.
pub(crate) fn layout(files: &[ArchiveEntry], choice: &LayoutChoice) -> Result<Layout> {
    let Some(only) = &choice.only_files else {
        return Roots::find(files).layout(files, choice);
    };
    let picked = files.iter().filter(|f| only.contains(&f.path));
    let picked: Vec<_> = picked.cloned().collect();
    // Другие корни здесь не варианты: лишнее уже отобрано.
    let roots = Roots {
        package: choice.package_root.iter().cloned().collect(),
        native: BTreeSet::new(),
    };
    let layout = roots.layout(&picked, choice)?;
    if picked.len() != only.len() || !layout.skipped.is_empty() {
        let lost = only.iter().find(|p| !files.iter().any(|f| f.path == **p));
        let lost = lost.or(layout.skipped.first());
        return Err(Error::new(
            "LAYOUT_FILES_LEFT",
            "Не все файлы мода удалось разместить",
            lost.map_or("", |p| p),
            "Перенесите этот файл к другому моду и повторите",
        ));
    }
    Ok(layout)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlannedFile {
    pub original_path: String,
    /// `package/…`, `natives/…` или `extra/…` (хранится, но в игру не передаётся).
    pub managed_path: String,
    pub size: u64,
    pub role: FileRole,
}

/// Предупреждение. UI выбирает перевод по `code`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub code: &'static str,
    pub severity: Severity,
    pub message: &'static str,
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Layout {
    pub choice: LayoutChoice,
    pub files: Vec<PlannedFile>,
    pub total_size: u64,
    /// Файлы архива, которые не попадут в библиотеку.
    pub skipped: Vec<String>,
    pub warnings: Vec<Notice>,
}

/// Найденные корни. Несколько значений — варианты, из которых выбирает пользователь.
#[derive(Debug, Default)]
pub(crate) struct Roots {
    pub package: BTreeSet<String>,
    pub native: BTreeSet<String>,
}

impl Roots {
    pub fn find(files: &[ArchiveEntry]) -> Self {
        let files = || {
            files
                .iter()
                .map(|f| f.path.as_str())
                .filter(|p| !is_junk(p))
        };
        let package = files().filter_map(content_root).map(Into::into).collect();
        let dlls: BTreeSet<_> = files()
            .filter(|p| extension(p) == "dll" && content_root(p).is_none())
            .map(parent)
            .collect();
        // Только внешние папки: DLL глубже относятся к ним же.
        let native = dlls
            .iter()
            .filter(|dir| !dlls.iter().any(|other| other != *dir && within(dir, other)))
            .map(|dir| (*dir).to_owned())
            .collect();
        Self { package, native }
    }

    /// Раскладка, которую можно предложить без вопроса. `None` — нужен выбор пользователя.
    pub fn recommended(&self, files: &[ArchiveEntry]) -> Option<Layout> {
        if self.package.len() > 1 || self.native.len() > 1 {
            return None;
        }
        let choice = LayoutChoice {
            package_root: self.package.first().cloned(),
            native_root: self.native.first().cloned(),
            service_files: Some(BTreeSet::new()),
            only_files: None,
        };
        // Папка вроде `menu` рядом с DLL может быть ресурсами самой DLL.
        if choice.package_root == choice.native_root {
            return None;
        }
        let layout = self.layout(files, &choice).ok()?;
        let doubtful = ["PROXY_DLL", "DLL_NOT_LOADED", "NESTED_DLL", "FILES_SKIPPED"];
        let clear = !layout.warnings.iter().any(|w| doubtful.contains(&w.code));
        clear.then_some(layout)
    }

    pub fn layout(&self, files: &[ArchiveEntry], choice: &LayoutChoice) -> Result<Layout> {
        let package = choice.package_root.as_deref();
        let native = choice.native_root.as_deref();
        for root in [package, native].into_iter().flatten() {
            if !files.iter().any(|f| within(parent(&f.path), root)) {
                return Err(Error::new(
                    "LAYOUT_ROOT_NOT_FOUND",
                    "Выбранной папки нет в архиве",
                    root,
                    "Выберите папку из списка файлов архива",
                ));
            }
        }

        let mut planned = Vec::new();
        let mut skipped = Vec::new();
        for file in files {
            let path = file.path.as_str();
            let Some((managed_path, role)) = self.place(path, choice) else {
                skipped.push(file.path.clone());
                continue;
            };
            planned.push(PlannedFile {
                original_path: file.path.clone(),
                managed_path,
                size: file.size,
                role,
            });
        }
        if !planned.iter().any(|f| is_loaded(f.role)) {
            return Err(Error::new(
                "LAYOUT_EMPTY",
                "В выбранных папках нет файлов мода",
                format!("{package:?} / {native:?}"),
                "Выберите папку, в которой лежат parts, regulation.bin или DLL мода",
            ));
        }
        Ok(Layout {
            choice: choice.clone(),
            total_size: planned.iter().map(|f| f.size).sum(),
            warnings: warnings(&planned, &skipped, choice),
            files: planned,
            skipped,
        })
    }

    fn place(&self, path: &str, choice: &LayoutChoice) -> Option<(String, FileRole)> {
        let package = choice.package_root.as_deref();
        let native = choice.native_root.as_deref();
        if choice.leaves_out(path) || self.is_other_variant(path, package, native) {
            return None;
        }
        let role = role(path);
        let in_package = package.and_then(|root| relative(path, root));
        if let Some(rel) = in_package
            && content_root(path) == package
        {
            let role = match extension(path).as_str() {
                ext if ext == "dll" || EXECUTABLES.contains(&ext) => FileRole::Unknown,
                _ => FileRole::Package,
            };
            return Some((format!("package/{rel}"), role));
        }
        if let Some(rel) = native.and_then(|root| relative(path, root)) {
            return Some((format!("natives/{rel}"), role));
        }
        let rel = in_package?;
        // Незнакомая папка рядом с данными игры: данные мода, если это не документация и не код.
        let is_data = rel.contains('/')
            && matches!(role, FileRole::Unknown | FileRole::Config)
            && !EXECUTABLES.contains(&extension(path).as_str());
        Some(if is_data {
            (format!("package/{rel}"), FileRole::Package)
        } else if extension(path) == "dll" {
            (format!("extra/{rel}"), FileRole::Unknown)
        } else {
            (format!("extra/{rel}"), role)
        })
    }

    /// Файл лежит в найденном корне, который не выбран (например, `Hardcore` при выборе `Normal`).
    fn is_other_variant(&self, path: &str, package: Option<&str>, native: Option<&str>) -> bool {
        let mut dir = parent(path);
        let root = loop {
            if self.package.contains(dir) {
                break dir;
            }
            if dir.is_empty() {
                return false;
            }
            dir = parent(dir);
        };
        ![package, native]
            .into_iter()
            .flatten()
            .any(|chosen| within(chosen, root))
    }
}

fn is_loaded(role: FileRole) -> bool {
    matches!(role, FileRole::Package | FileRole::Native | FileRole::Proxy)
}

fn warnings(planned: &[PlannedFile], skipped: &[String], choice: &LayoutChoice) -> Vec<Notice> {
    let mut list = Vec::new();
    let mut add = |code, message, paths: Vec<String>| {
        if !paths.is_empty() {
            list.push(Notice {
                code,
                severity: Severity::Warning,
                message,
                paths,
            });
        }
    };
    let pick = |test: &dyn Fn(&PlannedFile) -> bool| {
        let found = planned.iter().filter(|f| test(f));
        found.map(|f| f.original_path.clone()).collect::<Vec<_>>()
    };
    add(
        "NATIVE_DLL",
        "DLL — сторонний код с доступом к вашим данным. На вирусы файл не проверялся",
        pick(&|f| f.role == FileRole::Native),
    );
    add(
        "PROXY_DLL",
        "Имя DLL совпадает с системной. Для временного размещения нужен проверенный рецепт и согласие при запуске",
        pick(&|f| f.role == FileRole::Proxy),
    );
    add(
        "NESTED_DLL",
        "DLL лежат и во вложенных папках. Проверьте, не варианты ли это",
        pick(&|f| f.role == FileRole::Native && f.managed_path.matches('/').count() > 1),
    );
    add(
        "DLL_NOT_LOADED",
        "Эти DLL будут сохранены, но не загружены",
        pick(&|f| f.role == FileRole::Unknown && extension(&f.original_path) == "dll"),
    );
    add(
        "EXECUTABLE",
        "Среди файлов есть программы или скрипты. Runekeeper их не запускает",
        pick(&|f| EXECUTABLES.contains(&extension(&f.original_path).as_str())),
    );
    add(
        "NESTED_ARCHIVE",
        "Вложенные архивы не распаковываются",
        pick(&|f| ARCHIVES.contains(&extension(&f.original_path).as_str())),
    );
    let important = skipped
        .iter()
        .filter(|p| !choice.leaves_out(p) && !is_junk(p) && role(p) != FileRole::Readme);
    add(
        "FILES_SKIPPED",
        "Часть файлов не будет установлена",
        important.cloned().collect(),
    );
    list
}

/// Папка, относительно которой путь выглядит как данные игры.
pub(crate) fn content_root(path: &str) -> Option<&str> {
    let dir = parent(path);
    let mut start = 0;
    for part in dir.split('/').filter(|p| !p.is_empty()) {
        if GAME_DIRS.contains(&part.to_ascii_lowercase().as_str()) {
            return Some(path[..start].trim_end_matches('/'));
        }
        start += part.len() + 1;
    }
    file_name(path)
        .eq_ignore_ascii_case("regulation.bin")
        .then_some(dir)
}

/// Роль файла только по имени: подсказка для разметки, а не проверка.
pub fn role(path: &str) -> FileRole {
    let name = file_name(path).to_ascii_lowercase();
    match extension(path).as_str() {
        "dll" if PROXY_DLLS.contains(&name.as_str()) => FileRole::Proxy,
        "dll" => FileRole::Native,
        ext if CONFIGS.contains(&ext) => FileRole::Config,
        ext if READMES.contains(&ext) => FileRole::Readme,
        _ => FileRole::Unknown,
    }
}

/// Файл, без которого мод работает: по умолчанию он не ставится, но человек может его вернуть.
/// Судим только по имени.
pub fn optional_kind(path: &str) -> Option<&'static str> {
    if is_junk(path) {
        return Some("system");
    }
    let name = file_name(path).to_ascii_lowercase();
    let ext = extension(path);
    // `.log.1`, `.dll.bak-2026`: после метки не буква, иначе это часть слова.
    let marked = |mark: &str| {
        let mut found = name.match_indices(mark);
        found.any(|(at, _)| !name[at + mark.len()..].starts_with(char::is_alphabetic))
    };
    if LOADERS.contains(&name.as_str()) {
        Some("loader")
    } else if marked(".bak") || name.ends_with('~') || ["backup", "old", "orig"].contains(&&*ext) {
        Some("backup")
    } else if ["dmp", "mdmp"].contains(&&*ext) {
        Some("dump")
    } else if marked(".log") {
        Some("log")
    } else if ext == "dll" || content_root(path).is_some() {
        None
    } else {
        let dir = parent(path).to_ascii_lowercase();
        let inside = |names: &[&str]| dir.split('/').any(|part| names.contains(&part));
        let log = inside(LOG_DIRS).then_some("log");
        log.or(inside(DUMP_DIRS).then_some("dump"))
    }
}

/// Файл для показа человеку: роль, а для незнакомых файлов — что это по имени.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileHint {
    pub path: String,
    pub role: &'static str,
}

impl FileHint {
    pub fn new(path: &str, role: FileRole) -> Self {
        let ext = extension(path);
        let role = optional_kind(path).unwrap_or(match role {
            FileRole::Unknown if ext == "dll" => "idle_dll",
            FileRole::Unknown if EXECUTABLES.contains(&&*ext) => "program",
            known => known.as_str(),
        });
        Self {
            path: path.into(),
            role,
        }
    }
}

fn is_junk(path: &str) -> bool {
    path.starts_with("__MACOSX/")
        || [".DS_Store", "Thumbs.db", "desktop.ini"]
            .iter()
            .any(|junk| file_name(path).eq_ignore_ascii_case(junk))
}

pub(crate) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

pub(crate) fn extension(path: &str) -> String {
    let ext = file_name(path).rsplit_once('.').map_or("", |(_, ext)| ext);
    ext.to_ascii_lowercase()
}

pub(crate) fn relative<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    if root.is_empty() {
        return Some(path);
    }
    path.strip_prefix(root)?.strip_prefix('/')
}

/// `dir` совпадает с `root` или лежит внутри.
pub(crate) fn within(dir: &str, root: &str) -> bool {
    dir == root || relative(dir, root).is_some()
}
