//! Импорт ZIP на архивах, созданных в тесте. Только временные папки.
use std::{
    fs,
    io::{Cursor, Write},
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use er_core::*;
use er_providers::*;
use er_storage::{Locations, Storage, Workspace};
use tempfile::TempDir;
use uuid::Uuid;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

struct Env {
    dir: TempDir,
    workspace: Workspace,
    db: Storage,
}

async fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let workspace = Workspace::open(Locations {
        data: root.join("data"),
        config: root.join("config"),
        cache: root.join("cache"),
        library: root.join("data"),
    })
    .unwrap();
    let db = Storage::open(&workspace.db_path()).await.unwrap();
    Env { dir, workspace, db }
}

fn go(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn stored() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
}

/// Имя с `/` в конце — папка.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        writer.start_file(*name, stored()).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// Заменяет все вхождения: так получаются архивы, которые `ZipWriter` создать не даёт.
fn patch(mut bytes: Vec<u8>, from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let found: Vec<_> = (0..=bytes.len() - from.len())
        .filter(|&i| bytes[i..].starts_with(from))
        .collect();
    assert!(!found.is_empty());
    for i in found {
        bytes[i..i + to.len()].copy_from_slice(to);
    }
    bytes
}

/// Меняет поле в локальном и центральном заголовках каждой записи.
fn patch_headers(mut bytes: Vec<u8>, local: usize, central: usize, value: &[u8]) -> Vec<u8> {
    for i in 0..bytes.len() - 4 {
        let offset = match &bytes[i..i + 4] {
            b"PK\x03\x04" => local,
            b"PK\x01\x02" => central,
            _ => continue,
        };
        bytes[i + offset..i + offset + value.len()].copy_from_slice(value);
    }
    bytes
}

impl Env {
    fn archive(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    async fn preview(&self, path: &Path) -> Result<ImportPreview> {
        preview(&self.db, path, Limits::default(), go).await
    }

    async fn request(&self, path: &Path, target: Target, label: &str) -> ImportRequest {
        let preview = self.preview(path).await.unwrap();
        ImportRequest {
            archive: path.into(),
            archive_hash: preview.archive_hash,
            layout: preview.recommended.unwrap().choice,
            target,
            version_label: label.into(),
        }
    }

    async fn import(&self, request: ImportRequest) -> Result<Outcome> {
        import(&self.workspace, &self.db, request, Limits::default(), go).await
    }

    async fn install(&self, path: &Path, target: Target, label: &str) -> ModVersion {
        let request = self.request(path, target, label).await;
        match self.import(request).await.unwrap() {
            Outcome::Installed(version) => version,
            other => panic!("{other:?}"),
        }
    }

    fn version_dir(&self, version: &ModVersion) -> PathBuf {
        self.workspace.mod_version_dir(version.mod_id, version.id)
    }

    fn mods_dir(&self) -> PathBuf {
        self.workspace.locations().library.join("mods")
    }

    /// В staging остался только файл блокировки, в библиотеке `versions` папок версий.
    async fn assert_clean(&self, versions: usize) {
        let staging: Vec<_> = names(&self.workspace.staging_dir());
        assert!(
            staging.iter().all(|n| n == "import.lock"),
            "staging: {staging:?}"
        );
        let mods = names(&self.mods_dir());
        let dirs = mods.iter().map(|m| names(&self.mods_dir().join(m)).len());
        assert_eq!(dirs.sum::<usize>(), versions);
        let mut recorded = 0;
        for item in self.db.mods().await.unwrap() {
            recorded += self.db.mod_versions(item.id).await.unwrap().len();
        }
        assert_eq!(recorded, versions);
    }
}

fn names(dir: &Path) -> Vec<String> {
    let items = fs::read_dir(dir).unwrap();
    items
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn new_mod(name: &str) -> Target {
    Target::NewMod {
        name: name.into(),
        author: None,
        source_url: None,
    }
}

fn choice(package: Option<&str>, native: Option<&str>) -> LayoutChoice {
    LayoutChoice {
        package_root: package.map(Into::into),
        native_root: native.map(Into::into),
    }
}

fn plan(layout: &Layout) -> Vec<(&str, FileRole)> {
    let files = layout.files.iter();
    files.map(|f| (f.managed_path.as_str(), f.role)).collect()
}

fn codes(layout: &Layout) -> Vec<&str> {
    layout.warnings.iter().map(|w| w.code).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn installs_wrapped_package_with_index() {
    let env = env().await;
    let path = env.archive(
        "Свет.zip",
        &zip(&[
            ("Мод v1/", b""),
            ("Мод v1/Parts/AM_M.dcx", b"armor"),
            ("Мод v1/regulation.bin", b"params"),
            ("Мод v1/readme.txt", b"hi"),
            ("__MACOSX/Мод v1/._x", b"junk"),
        ]),
    );
    let preview = env.preview(&path).await.unwrap();
    assert_eq!(preview.suggested_name, "Свет");
    assert_eq!(preview.package_roots, ["Мод v1"]);
    assert!(preview.installed.is_empty());
    env.assert_clean(0).await; // осмотр ничего не пишет

    let version = env.install(&path, new_mod("Свет"), "1").await;
    let dir = env.version_dir(&version);
    assert_eq!(
        fs::read(dir.join("package/Parts/AM_M.dcx")).unwrap(),
        b"armor"
    );
    assert_eq!(fs::read(dir.join("extra/readme.txt")).unwrap(), b"hi");
    let files = env.db.mod_files(version.id).await.unwrap();
    let index: Vec<_> = files
        .iter()
        .map(|f| (f.managed_path.as_str(), f.content_hash, f.size, f.role))
        .collect();
    assert_eq!(
        index,
        [
            ("extra/readme.txt", Sha256::of(b"hi"), 2, FileRole::Readme),
            (
                "package/Parts/AM_M.dcx",
                Sha256::of(b"armor"),
                5,
                FileRole::Package
            ),
            (
                "package/regulation.bin",
                Sha256::of(b"params"),
                6,
                FileRole::Package
            ),
        ]
    );
    assert_eq!(files[1].original_path, "Мод v1/Parts/AM_M.dcx");
    env.assert_clean(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_deflate() {
    let env = env().await;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    writer.start_file("parts/a", options).unwrap();
    let data = b"0123456789".repeat(50_000);
    writer.write_all(&data).unwrap();
    let path = env.archive("a.zip", &writer.finish().unwrap().into_inner());
    let version = env.install(&path, new_mod("a"), "1").await;
    let stored = fs::read(env.version_dir(&version).join("package/parts/a")).unwrap();
    assert!(stored == data);
}

#[tokio::test(flavor = "multi_thread")]
async fn natives_are_flagged_and_keep_neighbours() {
    let env = env().await;
    let path = env.archive(
        "dll.zip",
        &zip(&[
            ("Mod/cool.dll", b"MZ"),
            ("Mod/cool/settings.ini", b"a=1"),
            ("Mod/setup.exe", b"MZ"),
        ]),
    );
    let layout = env.preview(&path).await.unwrap().recommended.unwrap();
    assert_eq!(
        plan(&layout),
        [
            ("natives/cool.dll", FileRole::Native),
            ("natives/cool/settings.ini", FileRole::Config),
            ("natives/setup.exe", FileRole::Unknown),
        ]
    );
    assert_eq!(codes(&layout), ["NATIVE_DLL", "EXECUTABLE"]);
    assert_eq!(layout.warnings[0].paths, ["Mod/cool.dll"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn uncertain_layout_needs_a_choice() {
    let env = env().await;
    let cases: &[&[(&str, &[u8])]] = &[
        // Два варианта пакета.
        &[
            ("Normal/regulation.bin", b"n"),
            ("Hardcore/regulation.bin", b"h"),
        ],
        // Базовый мод и дополнение.
        &[("parts/a", b"1"), ("Optional/parts/a", b"2")],
        // Две папки с DLL.
        &[("x64/a.dll", b"1"), ("debug/a.dll", b"2")],
        // DLL во вложенной папке может быть вариантом.
        &[("a.dll", b"1"), ("optional/b.dll", b"2")],
        // Папка рядом с DLL может принадлежать самой DLL.
        &[("a.dll", b"1"), ("menu/x.dds", b"2")],
        // Proxy-DLL.
        &[("dxgi.dll", b"1")],
        // DLL внутри данных игры.
        &[("parts/a", b"1"), ("parts/a.dll", b"2")],
        // Лишние файлы вне пакета.
        &[("mod/parts/a", b"1"), ("launcher.exe", b"2")],
        // Ничего знакомого.
        &[("c0000.dcx", b"1")],
    ];
    for files in cases {
        let path = env.archive("x.zip", &zip(files));
        let preview = env.preview(&path).await.unwrap();
        assert!(preview.recommended.is_none(), "{files:?}");
    }

    let path = env.archive(
        "x.zip",
        &zip(&[
            ("Normal/regulation.bin", b"n"),
            ("Hardcore/regulation.bin", b"h"),
            ("dll/a.dll", b"d"),
        ]),
    );
    let preview = env.preview(&path).await.unwrap();
    assert_eq!(preview.package_roots, ["Hardcore", "Normal"]);
    assert_eq!(preview.native_roots, ["dll"]);
    let layout = preview
        .layout(&choice(Some("Normal"), Some("dll")))
        .unwrap();
    assert_eq!(
        plan(&layout),
        [
            ("package/regulation.bin", FileRole::Package),
            ("natives/a.dll", FileRole::Native),
        ]
    );
    assert_eq!(layout.skipped, ["Hardcore/regulation.bin"]);

    // Ручной корень, который не распознан сам.
    let path = env.archive("y.zip", &zip(&[("my/other/a.bin", b"1")]));
    let preview = env.preview(&path).await.unwrap();
    assert!(preview.package_roots.is_empty());
    let layout = preview.layout(&choice(Some("my"), None)).unwrap();
    assert_eq!(plan(&layout), [("package/other/a.bin", FileRole::Package)]);
    for (bad, code) in [
        (choice(Some("nope"), None), "LAYOUT_ROOT_NOT_FOUND"),
        (choice(None, None), "LAYOUT_EMPTY"),
    ] {
        assert_eq!(preview.layout(&bad).unwrap_err().code, code);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_dangerous_archives() {
    let env = env().await;
    let one = |name: &str| zip(&[("parts/ok", b"1"), (name, b"evil")]);
    let link = {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .add_symlink("parts/link", "/etc/passwd", stored())
            .unwrap();
        writer.finish().unwrap().into_inner()
    };
    let truncated = {
        let bytes = one("parts/b");
        bytes[..bytes.len() - 30].to_vec()
    };
    let mut cases = vec![
        ("ARCHIVE_LINK", link),
        (
            "ARCHIVE_DUPLICATE_PATH",
            patch(zip(&[("parts/a1", b""), ("parts/a2", b"")]), b"a2", b"a1"),
        ),
        (
            "MOD_FILE_COLLISION",
            zip(&[("parts/A", b"1"), ("Parts/a", b"2")]),
        ),
        (
            "MOD_FILE_COLLISION",
            zip(&[("parts/a", b"1"), ("PARTS/A/b", b"2")]),
        ),
        (
            "ARCHIVE_DUPLICATE_PATH",
            zip(&[("parts/a", b"1"), ("parts/a/", b"")]),
        ),
        // Бит шифрования.
        (
            "ARCHIVE_ENCRYPTED",
            patch_headers(one("parts/b"), 6, 8, &[1, 0]),
        ),
        // Метод сжатия 14 (LZMA).
        (
            "ARCHIVE_UNSUPPORTED",
            patch_headers(one("parts/b"), 8, 10, &[14, 0]),
        ),
        (
            "ARCHIVE_UNSUPPORTED",
            b"7z\xBC\xAF\x27\x1C and more".to_vec(),
        ),
        ("ARCHIVE_UNSUPPORTED", b"Rar!\x1A\x07\x01\x00".to_vec()),
        ("ARCHIVE_DAMAGED", b"not a zip".to_vec()),
        ("ARCHIVE_DAMAGED", Vec::new()),
        ("ARCHIVE_DAMAGED", truncated),
    ];
    // Имя в локальном заголовке отличается от оглавления.
    let mut cloaked = one("parts/b");
    let at = cloaked.windows(7).position(|w| w == b"parts/b").unwrap();
    cloaked[at + 6] = b'c';
    cases.push(("ARCHIVE_DAMAGED", cloaked));

    let long = format!("parts/{}", "x".repeat(256));
    let deep = "a/".repeat(40) + "x";
    for name in [
        "../evil",
        "parts/../../evil",
        "/etc/evil",
        "C:/evil",
        "C:evil",
        r"..\evil",
        r"\\srv\x",
        "parts//x",
        "./x",
        "parts/nul",
        "parts/COM1.dcx",
        "parts/x.",
        "parts/x ",
        "parts/a:b",
        "../dir/",
        &long,
        &deep,
    ] {
        cases.push(("INVALID_MOD_PATH", one(name)));
    }
    for (code, bytes) in cases {
        let path = env.archive("bad.zip", &bytes);
        let error = env.preview(&path).await.unwrap_err();
        assert_eq!(error.code, code, "{error}");
        // Импорт проверяет архив сам и не полагается на предпросмотр.
        let request = ImportRequest {
            archive: path,
            archive_hash: Sha256::of(&bytes),
            layout: choice(Some(""), None),
            target: new_mod("bad"),
            version_label: "1".into(),
        };
        assert_eq!(env.import(request).await.unwrap_err().code, code);
    }
    let error = env.preview(env.dir.path()).await.unwrap_err();
    assert_eq!(error.code, "ARCHIVE_UNREADABLE");
    env.assert_clean(0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn enforces_limits() {
    let env = env().await;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for name in ["parts/a", "parts/b"] {
        writer.start_file(name, options).unwrap();
        writer.write_all(&vec![0; 1 << 20]).unwrap();
    }
    let path = env.archive("bomb.zip", &writer.finish().unwrap().into_inner());
    let default = Limits::default();
    for limits in [
        Limits {
            max_entries: 1,
            ..default
        },
        Limits {
            max_unpacked: (2 << 20) - 1,
            ..default
        },
        Limits {
            ratio_from: 1 << 20,
            ..default
        },
    ] {
        let error = preview(&env.db, &path, limits, go).await.unwrap_err();
        assert_eq!(error.code, "ARCHIVE_TOO_LARGE", "{limits:?}");
    }

    let request = env.request(&path, new_mod("a"), "1").await;
    let limits = Limits {
        min_free: u64::MAX,
        ..default
    };
    let error = import(&env.workspace, &env.db, request, limits, go).await;
    assert_eq!(error.unwrap_err().code, "DISK_FULL");
    env.assert_clean(0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_content_leaves_nothing() {
    let env = env().await;
    let good = zip(&[("parts/a", b"first"), ("parts/b", b"second")]);
    let mut bomb = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    bomb.start_file("parts/a", options).unwrap();
    bomb.write_all(&vec![0; 1 << 20]).unwrap();
    let bomb = bomb.finish().unwrap().into_inner();
    for bytes in [
        patch(good, b"second", b"sec0nd"), // CRC второго файла
        patch_headers(bomb, 22, 24, &10_u32.to_le_bytes()), // объявлено 10 байт вместо 1 МиБ
    ] {
        let path = env.archive("x.zip", &bytes);
        let request = env.request(&path, new_mod("a"), "1").await;
        assert_eq!(
            env.import(request).await.unwrap_err().code,
            "ARCHIVE_DAMAGED"
        );
        env.assert_clean(0).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_and_busy() {
    let env = env().await;
    let path = env.archive("a.zip", &zip(&[("parts/a", b"1"), ("parts/b", b"2")]));
    let stop = |p: Progress| match p {
        Progress {
            stage: Stage::Extracting,
            done: 1..,
            ..
        } => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    };
    let request = env.request(&path, new_mod("a"), "1").await;
    let result = import(
        &env.workspace,
        &env.db,
        request.clone(),
        Limits::default(),
        stop,
    )
    .await;
    assert_eq!(result.unwrap_err().code, "CANCELLED");
    env.assert_clean(0).await;

    let result = preview(
        &env.db,
        &path,
        Limits::default(),
        |_| ControlFlow::Break(()),
    )
    .await;
    assert_eq!(result.unwrap_err().code, "CANCELLED");

    // Пока идёт импорт, уборка не должна трогать его папку.
    let (workspace, db) = (env.workspace.clone(), env.db.clone());
    let handle = tokio::runtime::Handle::current();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let progress = move |p: Progress| {
        if p.stage == Stage::Extracting && p.done == 0 {
            let error = handle.block_on(recover(&workspace, &db)).unwrap_err();
            log.lock().unwrap().push(error.code);
        }
        ControlFlow::Continue(())
    };
    import(
        &env.workspace,
        &env.db,
        request,
        Limits::default(),
        progress,
    )
    .await
    .unwrap();
    assert_eq!(seen.lock().unwrap().first(), Some(&"IMPORT_BUSY"));
    env.assert_clean(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn new_version_keeps_the_old_one_and_repeat_is_recognised() {
    let env = env().await;
    let v1 = env.archive("v1.zip", &zip(&[("parts/a", b"old")]));
    let v2 = env.archive("v2.zip", &zip(&[("parts/a", b"new")]));
    let first = env.install(&v1, new_mod("a"), "1").await;
    let existing = Target::ExistingMod(first.mod_id);
    let second = env.install(&v2, existing.clone(), "2").await;
    assert_eq!(first.mod_id, second.mod_id);
    for (version, data) in [(&first, b"old"), (&second, b"new")] {
        let file = env.version_dir(version).join("package/parts/a");
        assert_eq!(fs::read(file).unwrap(), data);
        let files = env.db.mod_files(version.id).await.unwrap();
        assert_eq!(files[0].content_hash, Sha256::of(data));
    }

    // Копия архива под другим именем.
    let copy = env.archive("copy.zip", &fs::read(&v1).unwrap());
    let preview = env.preview(&copy).await.unwrap();
    assert_eq!(preview.installed, std::slice::from_ref(&first));
    let request = env.request(&copy, new_mod("other"), "9").await;
    let outcome = env.import(request).await.unwrap();
    assert_eq!(outcome, Outcome::AlreadyInstalled(first));
    env.assert_clean(2).await;

    let v3 = env.archive("v3.zip", &zip(&[("parts/a", b"third")]));
    for (target, code) in [
        (existing, "ALREADY_EXISTS"),
        (Target::ExistingMod(Uuid::new_v4()), "NOT_FOUND"),
        (new_mod(" "), "INVALID_VALUE"),
    ] {
        let request = env.request(&v3, target, "2").await;
        assert_eq!(env.import(request).await.unwrap_err().code, code);
    }
    // Архив подменили после предпросмотра.
    let mut request = env.request(&v3, new_mod("b"), "1").await;
    request.archive = v2;
    assert_eq!(
        env.import(request).await.unwrap_err().code,
        "ARCHIVE_CHANGED"
    );
    env.assert_clean(2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_record_removes_the_published_folder() {
    let env = env().await;
    let v1 = env.archive("v1.zip", &zip(&[("parts/a", b"old")]));
    let first = env.install(&v1, new_mod("a"), "1").await;
    let v2 = env.archive("v2.zip", &zip(&[("parts/a", b"new")]));
    let request = env
        .request(&v2, Target::ExistingMod(first.mod_id), "2")
        .await;

    // Метку занимают во время распаковки: запись в БД не удастся уже после переноса папки.
    let rival = ModVersion {
        id: Uuid::new_v4(),
        version_label: "2".into(),
        ..first.clone()
    };
    let (db, handle, mut done) = (env.db.clone(), tokio::runtime::Handle::current(), false);
    let progress = move |p: Progress| {
        if p.stage == Stage::Extracting && !std::mem::replace(&mut done, true) {
            handle
                .block_on(db.add_mod_version(None, &rival, &[]))
                .unwrap();
        }
        ControlFlow::Continue(())
    };
    let result = import(
        &env.workspace,
        &env.db,
        request,
        Limits::default(),
        progress,
    )
    .await;
    assert_eq!(result.unwrap_err().code, "ALREADY_EXISTS");
    assert_eq!(names(&env.workspace.staging_dir()), ["import.lock"]);
    let versions = names(&env.mods_dir().join(first.mod_id.to_string()));
    assert_eq!(versions, [first.id.to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn recovers_after_crash_at_each_step() {
    let env = env().await;
    let path = env.archive("a.zip", &zip(&[("parts/a", b"1")]));
    let kept = env.install(&path, new_mod("a"), "1").await;
    let staging = env.workspace.staging_dir();
    let job = |m: Uuid, v: Uuid| staging.join(format!("import-{m}_{v}"));

    // Сбой при распаковке.
    let unpacking = job(Uuid::new_v4(), Uuid::new_v4());
    fs::create_dir_all(unpacking.join("content/package")).unwrap();
    fs::write(unpacking.join("content/package/x"), "half").unwrap();
    // Сбой после переноса, до записи в БД: новый мод и новая версия существующего.
    for mod_id in [Uuid::new_v4(), kept.mod_id] {
        let version_id = Uuid::new_v4();
        fs::create_dir_all(job(mod_id, version_id)).unwrap();
        let published = env.workspace.mod_version_dir(mod_id, version_id);
        fs::create_dir_all(published.join("package")).unwrap();
    }
    // Сбой после записи в БД: версия остаётся.
    fs::create_dir_all(job(kept.mod_id, kept.id)).unwrap();
    // Чужое в staging и папку библиотеки без журнала уборка не трогает.
    fs::create_dir(staging.join("import-notes")).unwrap();
    let unknown = env.mods_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&unknown).unwrap();

    assert_eq!(recover(&env.workspace, &env.db).await.unwrap(), 4);
    assert_eq!(recover(&env.workspace, &env.db).await.unwrap(), 0);
    fs::remove_dir(staging.join("import-notes")).unwrap();
    fs::remove_dir(unknown).unwrap();
    env.assert_clean(1).await;
    assert!(env.version_dir(&kept).join("package/parts/a").is_file());
}
