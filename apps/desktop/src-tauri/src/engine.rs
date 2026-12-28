//! Установка закреплённого ME3 из официального выпуска (ADR 0001). Только по команде пользователя
//! и только в папку приложения: системный установщик и файлы Steam не участвуют.
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use er_core::{Error, Result, Sha256};
use er_storage::{Workspace, ensure_space};
use flate2::read::GzDecoder;
use reqwest::{Client, StatusCode, Url, redirect};
use sha2::Digest;
use uuid::Uuid;

pub const ENGINE: &str = "me3";
pub const TARGET: &str = "linux-amd64";
/// Архив и распакованные файлы вместе занимают меньше.
const SPACE: u64 = 256 * 1024 * 1024;
const REQUIRED: [&str; 4] = [
    "bin/me3",
    "bin/win64/me3.exe",
    "bin/win64/me3-launcher.exe",
    "bin/win64/me3_mod_host.dll",
];

/// Что скачать и чему файл обязан соответствовать.
#[derive(Clone, Debug)]
pub struct Release {
    pub url: String,
    pub size: u64,
    pub sha256: Sha256,
}

impl Default for Release {
    /// Размер и хеш записаны в ADR 0001 при проверке выпуска, а не взяты из сети.
    fn default() -> Self {
        Self {
            url: format!(
                "https://github.com/garyttierney/me3/releases/download/v{}/me3-{TARGET}.tar.gz",
                er_launch::ME3_VERSION
            ),
            size: 11_599_276,
            sha256: "0284fe3e7b223f3f8d7cfbd6011915f3916375e94f417dc266613a10adcfba17"
                .parse()
                .expect("хеш из ADR 0001"),
        }
    }
}

pub fn supported() -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64"))
}

pub fn unsupported() -> Error {
    Error::new(
        "ENGINE_PLATFORM_UNSUPPORTED",
        "Установка ME3 проверена только для Linux x64",
        std::env::consts::OS,
        "Профили и моды можно собирать, запуск на этой системе пока закрыт",
    )
}

pub fn dir(workspace: &Workspace) -> PathBuf {
    let version = workspace
        .tools_dir()
        .join(ENGINE)
        .join(er_launch::ME3_VERSION);
    version.join(TARGET)
}

/// GitHub отдаёт файл через свои же адреса. Другим сайтам запрос не уходит.
fn allowed(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let github = host == "github.com" || host.ends_with(".githubusercontent.com");
    (github && url.scheme() == "https") || (cfg!(test) && host == "127.0.0.1")
}

fn network(error: reqwest::Error) -> Error {
    // Адрес перенаправления содержит временную подпись, в текст ошибки он не попадает.
    let error = error.without_url();
    if error.is_redirect() {
        return Error::new(
            "ENGINE_SOURCE_UNTRUSTED",
            "Сервер перенаправил загрузку ME3 на посторонний адрес",
            error,
            "Ничего не установлено. Проверьте сеть и прокси и повторите",
        );
    }
    Error::new(
        "ENGINE_OFFLINE",
        "Не удалось скачать ME3: нет связи с GitHub",
        error,
        "Проверьте интернет и повторите. Профили, моды и копии сохранений работают без сети",
    )
}

fn disk(error: &io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::new(
            "DISK_FULL",
            "Недостаточно места на диске",
            error.kind(),
            "Освободите место и повторите",
        ),
        _ => Error::new(
            "ENGINE_IO",
            "Не удалось записать файлы ME3",
            error,
            "Проверьте права на папку приложения и повторите",
        ),
    }
}

fn mismatch(detail: String) -> Error {
    Error::new(
        "ENGINE_HASH_MISMATCH",
        "Скачанный файл не совпал с проверенным выпуском ME3",
        detail,
        "Файл удалён, ничего не установлено. Повторите загрузку, а если ошибка останется, проверьте сеть и прокси",
    )
}

fn matches(path: &Path, release: &Release) -> io::Result<bool> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() != release.size {
        return Ok(false);
    }
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hasher.finalize()[..] == release.sha256.0),
            n => hasher.update(&buffer[..n]),
        }
    }
}

/// Удаляет недокачанный файл и при ошибке, и при отмене: отмена просто отбрасывает `fetch`.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Возвращает проверенный архив. Уже скачанный и целый берётся без сети.
pub async fn fetch(
    workspace: &Workspace,
    release: &Release,
    mut report: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let downloads = workspace.downloads_dir();
    let ready = downloads.join(format!("me3-{}-{TARGET}.tar.gz", er_launch::ME3_VERSION));
    if matches(&ready, release).unwrap_or(false) {
        return Ok(ready);
    }
    ensure_space(&downloads, SPACE)?;
    let policy = redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 5 {
            attempt.error("слишком много перенаправлений")
        } else if allowed(attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("посторонний адрес")
        }
    });
    let client = Client::builder()
        .user_agent(concat!("runekeeper/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .redirect(policy)
        .build()
        .map_err(network)?;
    let mut response = client.get(&release.url).send().await.map_err(network)?;
    if response.status() != StatusCode::OK {
        return Err(Error::new(
            "ENGINE_DOWNLOAD_REFUSED",
            "GitHub не отдал файл ME3",
            response.status(),
            "Повторите позже. Профили и моды при этом доступны",
        ));
    }
    if let Some(size) = response.content_length().filter(|s| *s != release.size) {
        return Err(mismatch(format!(
            "размер {size}, ожидалось {}",
            release.size
        )));
    }

    let part = Part(downloads.join(format!("me3-{}.part", Uuid::new_v4())));
    let mut file = File::create_new(&part.0).map_err(|e| disk(&e))?;
    let mut hasher = sha2::Sha256::new();
    let mut done = 0;
    report(done, release.size);
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        done += chunk.len() as u64;
        if done > release.size {
            return Err(mismatch(format!("файл больше {} байт", release.size)));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| disk(&e))?;
        report(done, release.size);
    }
    let hash = Sha256(hasher.finalize().into());
    if hash != release.sha256 {
        return Err(mismatch(format!(
            "SHA-256 {hash}, ожидался {}",
            release.sha256
        )));
    }
    file.sync_all().map_err(|e| disk(&e))?;
    fs::rename(&part.0, &ready).map_err(|e| disk(&e))?;
    Ok(ready)
}

/// Распаковывает проверенный архив рядом и подменяет папку целиком.
pub fn unpack(archive: &Path, target: &Path) -> Result<()> {
    let parent = target.parent().expect("у папки ME3 есть родитель");
    fs::create_dir_all(parent).map_err(|e| disk(&e))?;
    let staging = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(parent)
        .map_err(|e| disk(&e))?;
    let next = staging.path().join("next");
    let file = File::open(archive).map_err(|e| disk(&e))?;
    // Содержимое уже сверено с ADR 0001, а `unpack` не выпускает пути за пределы папки.
    tar::Archive::new(GzDecoder::new(file))
        .unpack(&next)
        .map_err(|e| disk(&e))?;
    if let Some(name) = REQUIRED.iter().find(|name| !next.join(name).is_file()) {
        return Err(Error::new(
            "ENGINE_DAMAGED",
            "В архиве ME3 не хватает файлов",
            name,
            "Повторите установку",
        ));
    }
    let previous = staging.path().join("previous");
    let replaced = match fs::rename(target, &previous) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(disk(&e)),
    };
    fs::rename(&next, target).map_err(|e| {
        if replaced {
            let _ = fs::rename(&previous, target);
        }
        disk(&e)
    })
}
