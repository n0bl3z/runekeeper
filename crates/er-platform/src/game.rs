//! Проверка папки игры. Только чтение.
use std::{
    io,
    path::{Path, PathBuf},
};

use er_core::{
    ELDEN_RING, Error, GameInstallation, InstallationStatus, Result, Sha256, SourceKind,
};
use uuid::Uuid;

use crate::{
    files::{is_absent, read, warning},
    pe,
};

const EXE: &str = "eldenring.exe";
const REGULATION: &str = "regulation.bin";
/// Файлы, без которых игра неполная. DLC не обязательно, поэтому его архивов здесь нет.
const EXPECTED: [&str; 10] = [
    REGULATION,
    "oo2core_6_win64.dll",
    "Data0.bdt",
    "Data0.bhd",
    "Data1.bdt",
    "Data1.bhd",
    "Data2.bdt",
    "Data2.bhd",
    "Data3.bdt",
    "Data3.bhd",
];
const MAX_EXE: u64 = 1024 * 1024 * 1024;
const MAX_REGULATION: u64 = 256 * 1024 * 1024;

/// Установка и причины её состояния.
#[derive(Clone, Debug)]
pub struct Found {
    pub installation: GameInstallation,
    pub issues: Vec<Error>,
}

/// Проверяет папку игры, её подпапку `Game` или сам `eldenring.exe`.
/// `game_root` — папка с `eldenring.exe`. Ничего не сохраняет.
pub fn inspect(path: &Path) -> Result<Found> {
    let exe_path = locate(path)?;
    let bytes = read(&exe_path, MAX_EXE).map_err(|e| io_error(&exe_path, &e))?;
    let version = check_exe(&bytes)?;
    let game_root = exe_path.parent().expect("у файла есть папка").to_path_buf();

    let mut issues = Vec::new();
    let mut status = InstallationStatus::Configured;
    let mut missing = Vec::new();
    for name in EXPECTED {
        let file = game_root.join(name);
        match file.metadata() {
            Ok(meta) if meta.is_file() => {}
            Err(e) if !is_absent(&e) => issues.push(unreadable(&file, &e)),
            _ => missing.push(name),
        }
    }
    if !missing.is_empty() {
        status = InstallationStatus::Unsupported;
        issues.push(Error::new(
            "GAME_INCOMPLETE",
            "В папке игры не хватает файлов",
            missing.join(", "),
            "Проверьте целостность файлов игры в Steam или выберите другую папку",
        ));
    }
    let regulation = game_root.join(REGULATION);
    let regulation_hash = match read(&regulation, MAX_REGULATION) {
        Ok(bytes) => Some(Sha256::of(&bytes)),
        Err(e) => {
            if !is_absent(&e) {
                issues.push(unreadable(&regulation, &e));
            }
            None
        }
    };
    Ok(Found {
        installation: GameInstallation {
            id: Uuid::new_v4(),
            game_id: ELDEN_RING.into(),
            source_kind: SourceKind::Manual,
            exe_path,
            game_root,
            display_name: "ELDEN RING".into(),
            version,
            exe_hash: Some(Sha256::of(&bytes)),
            regulation_hash,
            steam_library: None,
            steam_app_id: None,
            status,
        },
        issues,
    })
}

fn locate(path: &Path) -> Result<PathBuf> {
    let path = dunce::canonicalize(path).map_err(|e| io_error(path, &e))?;
    if path.is_dir() {
        for exe in [path.join(EXE), path.join("Game").join(EXE)] {
            match dunce::canonicalize(&exe) {
                Ok(exe) => return check_name(exe),
                Err(e) if is_absent(&e) => {}
                Err(e) => return Err(io_error(&exe, &e)),
            }
        }
        return Err(io_error(&path.join(EXE), &io::ErrorKind::NotFound.into()));
    }
    check_name(path)
}

fn check_name(exe: PathBuf) -> Result<PathBuf> {
    if exe
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(EXE))
    {
        return Ok(exe);
    }
    Err(Error::new(
        "EXE_WRONG_NAME",
        "Выбран не файл игры",
        exe.display(),
        "Выберите eldenring.exe или папку игры. start_protected_game.exe не подходит",
    ))
}

/// Возвращает FILEVERSION. Это версия файла, она не совпадает с номером патча в меню игры.
fn check_exe(bytes: &[u8]) -> Result<Option<String>> {
    let info = pe::version_info(bytes).map_err(|detail| {
        Error::new(
            "EXE_NOT_PE64",
            "Файл не является 64-битной программой Windows",
            detail,
            "Проверьте целостность файлов игры или выберите другой файл",
        )
    })?;
    let product = info.product.unwrap_or_default();
    let name = product.to_uppercase();
    if !name.contains("ELDEN RING") || name.contains("NIGHTREIGN") {
        return Err(Error::new(
            "EXE_NOT_ELDEN_RING",
            "Метаданные файла не похожи на Elden Ring",
            format!("ProductName {product:?}"),
            "Выберите eldenring.exe из папки Elden Ring. Другие игры не поддерживаются",
        ));
    }
    Ok(info.file_version)
}

fn io_error(path: &Path, error: &io::Error) -> Error {
    let detail = format!("{}: {error}", path.display());
    if is_absent(error) {
        return Error::new(
            "GAME_NOT_FOUND",
            "Файл игры не найден",
            detail,
            "Подключите диск с игрой или укажите её папку заново",
        );
    }
    Error::new(
        "GAME_UNREADABLE",
        "Не удалось прочитать файл игры",
        detail,
        "Проверьте права на папку игры и состояние диска",
    )
}

fn unreadable(path: &Path, error: &io::Error) -> Error {
    warning(
        "GAME_FILE_UNREADABLE",
        "Не удалось проверить файл игры",
        format!("{}: {error}", path.display()),
        "Проверьте права на папку игры и состояние диска",
    )
}
