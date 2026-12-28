//! Рабочее пространство, миграции и отказы при открытии. Только временные папки.
use std::{fs, path::Path};

use er_core::{EngineStatus, EngineVersion, Sha256};
use er_storage::{Locations, Storage, Workspace, ensure_space};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use uuid::Uuid;

fn locations(root: &Path) -> Locations {
    Locations {
        data: root.join("Данные Runekeeper"),
        config: root.join("config"),
        cache: root.join("cache"),
        library: root.join("Данные Runekeeper"),
    }
}

async fn raw(path: &Path) -> SqliteConnection {
    SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(path))
        .await
        .unwrap()
}

async fn open_error(path: &Path) -> &'static str {
    Storage::open(path).await.unwrap_err().code
}

#[tokio::test]
async fn migrates_from_scratch_and_reopens_with_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = Workspace::open(locations(dir.path())).unwrap().db_path();
    let engine = EngineVersion {
        id: Uuid::new_v4(),
        engine: "me3".into(),
        version: "0.14.0".into(),
        target: "linux-amd64".into(),
        artifact_hash: Sha256::of(b"me3"),
        path: dir.path().join("me3"),
        status: EngineStatus::Installed,
    };

    let db = Storage::open(&path).await.unwrap();
    db.save_engine_version(&engine).await.unwrap();
    db.close().await;

    let db = Storage::open(&path).await.unwrap();
    assert_eq!(db.engine_versions().await.unwrap(), [engine]);
    db.close().await;

    let mut raw = raw(&path).await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE '\\_%' ESCAPE '\\'
         ORDER BY name",
    )
    .fetch_all(&mut raw)
    .await
    .unwrap();
    assert_eq!(
        tables,
        [
            "accepted_dlls",
            "agent_log",
            "agent_requests",
            "base_transition",
            "dependencies",
            "engine_versions",
            "installations",
            "launch_sessions",
            "mod_files",
            "mod_versions",
            "mods",
            "own_proxies",
            "profile_mods",
            "profile_proxies",
            "profile_snapshots",
            "profiles",
            "proxy_backups",
            "proxy_journal",
            "proxy_settings",
            "runtimes",
            "safe_mode_runs",
            "save_backups",
            "snapshot_mods",
            "sqlite_sequence",
        ]
    );
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&mut raw)
        .await
        .unwrap();
    assert_eq!(mode, "wal");
}

#[tokio::test]
async fn refuses_newer_and_modified_schema_without_changes() {
    let dir = tempfile::tempdir().unwrap();
    for (sql, code) in [
        (
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (9999, 'future', 1, x'00', 0)",
            "DB_TOO_NEW",
        ),
        (
            "UPDATE _sqlx_migrations SET checksum = x'00'",
            "DB_SCHEMA_MISMATCH",
        ),
    ] {
        let path = dir.path().join(format!("{code}.sqlite"));
        Storage::open(&path).await.unwrap().close().await;
        let mut conn = raw(&path).await;
        sqlx::query(sql).execute(&mut conn).await.unwrap();
        conn.close().await.unwrap();

        let before = fs::read(&path).unwrap();
        assert_eq!(open_error(&path).await, code);
        assert!(before == fs::read(&path).unwrap(), "{code}: файл изменён");
    }
}

#[tokio::test]
async fn reports_corrupt_database_and_keeps_the_file() {
    let dir = tempfile::tempdir().unwrap();

    let garbage = dir.path().join("garbage.sqlite");
    let bytes = "это не SQLite".repeat(500);
    fs::write(&garbage, &bytes).unwrap();
    assert_eq!(open_error(&garbage).await, "DB_CORRUPT");
    assert_eq!(fs::read_to_string(&garbage).unwrap(), bytes);

    // Заголовок цел, испорчены страницы после первой.
    let damaged = dir.path().join("damaged.sqlite");
    Storage::open(&damaged).await.unwrap().close().await;
    let mut bytes = fs::read(&damaged).unwrap();
    assert!(bytes.len() > 8192);
    bytes[4096..].fill(0xAA);
    fs::write(&damaged, &bytes).unwrap();
    assert_eq!(open_error(&damaged).await, "DB_CORRUPT");
    assert!(bytes == fs::read(&damaged).unwrap(), "файл изменён");
}

#[tokio::test]
async fn reports_unavailable_database_path() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("нет папки").join("launcher.sqlite");
    assert_eq!(open_error(&missing).await, "DB_ACCESS_DENIED");

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"\xff.sqlite");
        let path = dir.path().join(name);
        assert_eq!(open_error(&path).await, "DB_PATH_UNSUPPORTED");
        assert!(!path.exists());
    }
}

#[test]
fn workspace_creates_folders_and_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("Моды на другом диске");
    fs::create_dir(&library).unwrap();
    let locations = Locations {
        library: library.clone(),
        ..locations(dir.path())
    };
    Workspace::open(locations.clone()).unwrap();
    let workspace = Workspace::open(locations.clone()).unwrap();

    for path in [
        &locations.config,
        &workspace.tools_dir(),
        &workspace.downloads_dir(),
        &workspace.staging_dir(),
        &locations.data.join("db"),
        &locations.data.join("profiles"),
    ] {
        assert_eq!(fs::read_dir(path).unwrap().count(), 0, "{path:?}");
    }
    assert!(workspace.staging_dir().starts_with(&library));
    let version = workspace.mod_version_dir(Uuid::new_v4(), Uuid::new_v4());
    assert!(version.starts_with(library.join("mods")) && !version.exists());
}

#[test]
fn workspace_reports_unusable_folders() {
    let dir = tempfile::tempdir().unwrap();
    let good = locations(dir.path());
    let code = |locations| Workspace::open(locations).unwrap_err().code;

    let relative = Locations {
        config: "config".into(),
        ..good.clone()
    };
    assert_eq!(code(relative), "INVALID_PATH");

    let detached = Locations {
        library: dir.path().join("отключённый диск"),
        ..good.clone()
    };
    assert_eq!(code(detached.clone()), "LIBRARY_NOT_FOUND");
    assert!(!detached.library.exists());

    let file = dir.path().join("file");
    fs::write(&file, "данные").unwrap();
    let occupied = Locations {
        cache: file.clone(),
        ..good.clone()
    };
    assert_eq!(code(occupied), "WORKSPACE_IO");
    assert_eq!(fs::read_to_string(&file).unwrap(), "данные");

    let error = ensure_space(dir.path(), u64::MAX).unwrap_err();
    assert_eq!(error.code, "DISK_FULL");
}

#[cfg(unix)]
#[test]
fn workspace_reports_read_only_folder() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let locked = dir.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
    let result = Workspace::open(Locations {
        library: locked.clone(),
        data: locked.clone(),
        ..locations(dir.path())
    });
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(result.unwrap_err().code, "WORKSPACE_ACCESS_DENIED");
}

// Переменные среды задаём дочернему процессу, чтобы не менять их для остальных тестов.
#[cfg(target_os = "linux")]
#[test]
fn system_locations_follow_xdg() {
    const ROOT: &str = "RUNEKEEPER_TEST_XDG";
    if let Some(root) = std::env::var_os(ROOT) {
        let root = Path::new(&root);
        let found = Locations::system().unwrap();
        assert_eq!(found.data, root.join("data/runekeeper"));
        assert_eq!(found.config, root.join("config/runekeeper"));
        assert_eq!(found.cache, root.join("cache/runekeeper"));
        assert_eq!(found.library, found.data);
        assert!(!found.data.exists());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "system_locations_follow_xdg"])
        .env(ROOT, dir.path())
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_CACHE_HOME", dir.path().join("cache"))
        .status()
        .unwrap();
    assert!(status.success());
}
