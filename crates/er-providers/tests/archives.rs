//! C03: безопасный импорт 7z, отказ RAR (`RAR_UNSUPPORTED`), определение формата
//! по содержимому, многотомные и зашифрованные архивы, бомбы, огромный словарь,
//! повреждения, отмена и откат при сбое посреди импорта.
use std::{
    fs,
    io::{Cursor, Write},
    ops::ControlFlow,
    path::{Path, PathBuf},
};

use er_core::*;
use er_providers::*;
use er_storage::{Locations, Storage, Workspace};
use sevenz_rust2::{
    ArchiveEntry as SzEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, Password,
    SourceReader,
    encoder_options::{AesEncoderOptions, Lzma2Options, LzmaOptions, PpmdOptions},
};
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
        ..Default::default()
    }
}

fn names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, data) in files {
        writer.start_file(*name, opts).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn fast_lzma2() -> Vec<EncoderConfiguration> {
    let mut opt = Lzma2Options::from_level(0);
    opt.set_dictionary_size(64 * 1024);
    vec![opt.into()]
}

/// Собирает не-solid 7z с быстрым LZMA2 (словарь 64 КиБ). Имя с `/` в конце — папка.
fn sz_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    sz_with_methods(files, fast_lzma2(), false)
}

fn sz_with_methods(
    files: &[(&str, &[u8])],
    methods: Vec<EncoderConfiguration>,
    encrypt_header: bool,
) -> Vec<u8> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(methods);
    writer.set_encrypt_header(encrypt_header);
    for (name, data) in files {
        if let Some(dir_name) = name.strip_suffix('/') {
            writer
                .push_archive_entry(SzEntry::new_directory(dir_name), None::<Cursor<&[u8]>>)
                .unwrap();
        } else if data.is_empty() {
            let mut entry = SzEntry::new_file(name);
            entry.has_stream = false;
            writer
                .push_archive_entry(entry, None::<Cursor<&[u8]>>)
                .unwrap();
        } else {
            writer
                .push_archive_entry(SzEntry::new_file(name), Some(Cursor::new(*data)))
                .unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

/// Собирает solid 7z: все файлы сжимаются в один блок.
fn sz_solid(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(fast_lzma2());
    let mut entries = Vec::new();
    let mut readers = Vec::new();
    for (name, data) in files {
        entries.push(SzEntry::new_file(name));
        readers.push(SourceReader::new(Cursor::new(*data)));
    }
    writer.push_archive_entries(entries, readers).unwrap();
    writer.finish().unwrap().into_inner()
}

/// Пересчитывает NextHeaderCRC и StartHeaderCRC после точечной правки заголовка 7z.
fn resign_7z_header(mut bytes: Vec<u8>, edit_header: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let next_offset = u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
    let next_size = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) as usize;
    let start = 32 + next_offset;
    let end = start + next_size;
    edit_header(&mut bytes[start..end]);
    let next_crc = crc32fast::hash(&bytes[start..end]);
    bytes[28..32].copy_from_slice(&next_crc.to_le_bytes());
    let start_crc = crc32fast::hash(&bytes[12..32]);
    bytes[8..12].copy_from_slice(&start_crc.to_le_bytes());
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

    async fn assert_clean(&self, versions: usize) {
        let staging = names(&self.workspace.staging_dir());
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

#[tokio::test(flavor = "multi_thread")]
async fn imports_7z_wrapped_solid_codecs_empty_files_and_repair() {
    let env = env().await;
    let payload = b"0123456789abcdef".repeat(4096);
    let path = env.archive(
        "Свет.7z",
        &sz_bytes(&[
            ("Мод v1/", b""),
            ("Мод v1/Parts/AM_M.dcx", &payload),
            ("Мод v1/regulation.bin", b"params"),
            ("Мод v1/empty.txt", b""),
            ("Мод v1/readme.txt", b"hi"),
            ("__MACOSX/Мод v1/._x", b"junk"),
        ]),
    );
    let prev = env.preview(&path).await.unwrap();
    assert_eq!(prev.format, ArchiveFormat::SevenZ);
    assert_eq!(prev.suggested_name, "Свет");
    assert_eq!(prev.package_roots, ["Мод v1"]);
    assert!(prev.installed.is_empty());
    env.assert_clean(0).await;

    let version = env.install(&path, new_mod("Свет"), "1").await;
    let dir = env.version_dir(&version);
    assert_eq!(
        fs::read(dir.join("package/Parts/AM_M.dcx")).unwrap(),
        payload
    );
    assert_eq!(
        fs::read(dir.join("package/regulation.bin")).unwrap(),
        b"params"
    );
    assert_eq!(fs::read(dir.join("extra/empty.txt")).unwrap(), b"");
    assert_eq!(fs::read(dir.join("extra/readme.txt")).unwrap(), b"hi");
    assert!(
        verify_version(&env.workspace, &env.db, version.id)
            .await
            .unwrap()
            .intact()
    );
    env.assert_clean(1).await;

    // Повторный импорт узнаёт версию, а при порче файла — чинит.
    let req = env.request(&path, new_mod("Дубль"), "2").await;
    assert_eq!(
        env.import(req).await.unwrap(),
        Outcome::AlreadyInstalled(version.clone())
    );
    fs::write(dir.join("package/regulation.bin"), b"broken").unwrap();
    assert!(
        !verify_version(&env.workspace, &env.db, version.id)
            .await
            .unwrap()
            .intact()
    );
    let req = env.request(&path, new_mod("Ремонт"), "3").await;
    assert_eq!(
        env.import(req).await.unwrap(),
        Outcome::AlreadyInstalled(version.clone())
    );
    assert!(
        verify_version(&env.workspace, &env.db, version.id)
            .await
            .unwrap()
            .intact()
    );

    // Solid-блок (в том числе выбор только части файлов из блока).
    let solid = env.archive(
        "solid.7z",
        &sz_solid(&[
            ("Normal/parts/a.dcx", b"normal-data"),
            ("Hardcore/parts/b.dcx", b"hardcore-data"),
            ("Hardcore/regulation.bin", b"hc-reg"),
        ]),
    );
    let prev = env.preview(&solid).await.unwrap();
    assert!(prev.recommended.is_none());
    let req = ImportRequest {
        archive: solid,
        archive_hash: prev.archive_hash,
        layout: choice(Some("Hardcore"), None),
        target: new_mod("Solid"),
        version_label: "1".into(),
    };
    let Outcome::Installed(solid_v) = env.import(req).await.unwrap() else {
        panic!("expected Installed");
    };
    assert_eq!(
        fs::read(env.version_dir(&solid_v).join("package/parts/b.dcx")).unwrap(),
        b"hardcore-data"
    );
    assert_eq!(
        fs::read(env.version_dir(&solid_v).join("package/regulation.bin")).unwrap(),
        b"hc-reg"
    );

    // Проверка всех чистых Rust-кодеков 7z: Copy, LZMA, Deflate, BZip2, PPMd.
    let codecs: Vec<(&str, EncoderConfiguration)> = vec![
        ("copy", EncoderConfiguration::new(EncoderMethod::COPY)),
        ("lzma", LzmaOptions::from_level(0).into()),
        ("deflate", EncoderConfiguration::new(EncoderMethod::DEFLATE)),
        ("bzip2", EncoderConfiguration::new(EncoderMethod::BZIP2)),
        ("ppmd", PpmdOptions::default().into()),
    ];
    for (idx, (label, cfg)) in codecs.into_iter().enumerate() {
        let p = env.archive(
            &format!("{label}.7z"),
            &sz_with_methods(&[("parts/item.dcx", label.as_bytes())], vec![cfg], false),
        );
        let v = env.install(&p, new_mod(label), &idx.to_string()).await;
        assert_eq!(
            fs::read(env.version_dir(&v).join("package/parts/item.dcx")).unwrap(),
            label.as_bytes()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn detects_format_by_content_not_extension_and_refuses_rar() {
    let env = env().await;

    // 7z под расширениями .zip, .bin и вообще без расширения.
    for (i, name) in ["disguised.zip", "disguised.bin", "no_extension"]
        .into_iter()
        .enumerate()
    {
        let body = format!("from-7z-{i}");
        let p = env.archive(name, &sz_bytes(&[("parts/a.dcx", body.as_bytes())]));
        assert_eq!(env.preview(&p).await.unwrap().format, ArchiveFormat::SevenZ);
        let v = env.install(&p, new_mod(&format!("sz-{i}")), "1").await;
        assert_eq!(
            fs::read(env.version_dir(&v).join("package/parts/a.dcx")).unwrap(),
            body.as_bytes()
        );
    }

    // ZIP под расширениями .7z, .rar и .bin.
    for (i, name) in ["zip_as.7z", "zip_as.rar", "zip_as.bin"]
        .into_iter()
        .enumerate()
    {
        let body = format!("from-zip-{i}");
        let p = env.archive(name, &zip_bytes(&[("parts/b.dcx", body.as_bytes())]));
        assert_eq!(env.preview(&p).await.unwrap().format, ArchiveFormat::Zip);
        let v = env.install(&p, new_mod(&format!("zip-{i}")), "1").await;
        assert_eq!(
            fs::read(env.version_dir(&v).join("package/parts/b.dcx")).unwrap(),
            body.as_bytes()
        );
    }

    // RAR4 и RAR5 под любыми расширениями дают понятный отказ RAR_UNSUPPORTED с советом.
    let rar4 = b"Rar!\x1A\x07\x00\xCF\x90\x73\x00\x00\x0D\x00\x00\x00".to_vec();
    let rar5 = b"Rar!\x1A\x07\x01\x00\xF3\xE1\x82\xEB\x0B\x01\x05\x07".to_vec();
    for (name, bytes) in [
        ("mod.rar", &rar4),
        ("mod5.rar", &rar5),
        ("rar_as.zip", &rar5),
        ("rar_as.7z", &rar4),
        ("rar_as.bin", &rar5),
    ] {
        let p = env.archive(name, bytes);
        let err = env.preview(&p).await.unwrap_err();
        assert_eq!(err.code, "RAR_UNSUPPORTED", "{name}: {err}");
        assert!(
            err.fix.contains("папк"),
            "совет должен предлагать распаковать и импортировать папку: {}",
            err.fix
        );
        let req = ImportRequest {
            archive: p,
            archive_hash: Sha256::of(bytes),
            layout: choice(Some(""), None),
            target: new_mod("rar"),
            version_label: "1".into(),
        };
        assert_eq!(env.import(req).await.unwrap_err().code, "RAR_UNSUPPORTED");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_all_zip_equivalent_threats_in_7z() {
    let env = env().await;
    let one = |name: &str| sz_bytes(&[("parts/ok", b"1"), (name, b"evil")]);

    // Ссылка Unix (0o120777 << 16), FIFO (0o010644 << 16), Windows reparse point (0x400), anti-item.
    let special_entry = |edit: fn(&mut SzEntry)| {
        let mut w = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
        w.set_content_methods(fast_lzma2());
        w.push_archive_entry(SzEntry::new_file("parts/ok"), Some(Cursor::new(&b"1"[..])))
            .unwrap();
        let mut e = SzEntry::new_file("parts/special");
        edit(&mut e);
        let reader = if e.is_anti_item {
            e.has_stream = false;
            None
        } else {
            Some(Cursor::new(&b"/etc/passwd"[..]))
        };
        w.push_archive_entry(e, reader).unwrap();
        w.finish().unwrap().into_inner()
    };

    let unix_symlink = special_entry(|e| {
        e.has_windows_attributes = true;
        e.windows_attributes = 0o120_777 << 16;
    });
    let unix_fifo = special_entry(|e| {
        e.has_windows_attributes = true;
        e.windows_attributes = 0o010_644 << 16;
    });
    let win_reparse = special_entry(|e| {
        e.has_windows_attributes = true;
        e.windows_attributes = 0x0400;
    });
    let anti_item = special_entry(|e| {
        e.is_anti_item = true;
    });

    // Зашифрованный 7z: только содержимое и заголовок целиком.
    let enc_methods = vec![
        AesEncoderOptions::new(Password::from("secret")).into(),
        fast_lzma2().pop().unwrap(),
    ];
    let encrypted_content = sz_with_methods(&[("parts/a", b"secret")], enc_methods.clone(), false);
    let encrypted_header = sz_with_methods(&[("parts/a", b"secret")], enc_methods, true);

    // Неподдерживаемый метод сжатия в заголовке (подменяем COPY [0x01, 0x00] на неизвестный [0x01, 0x99]).
    let unknown_codec = resign_7z_header(
        sz_with_methods(
            &[("parts/a", b"data")],
            vec![EncoderConfiguration::new(EncoderMethod::COPY)],
            false,
        ),
        |hdr| {
            // В K_UNPACK_INFO -> K_FOLDER -> coder: flags=0x01 (id_size=1), method_id=0x00 (COPY).
            let pos = hdr
                .windows(3)
                .position(|w| w == [0x0B, 0x01, 0x00])
                .expect("K_FOLDER header");
            // После K_FOLDER (0x0B), num_folders (0x01), external (0x00): num_coders (0x01), flags (0x01), id (0x00).
            assert_eq!(hdr[pos + 3..pos + 6], [0x01, 0x01, 0x00]);
            hdr[pos + 5] = 0x99;
        },
    );

    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("ARCHIVE_LINK", unix_symlink),
        ("ARCHIVE_LINK", unix_fifo),
        ("ARCHIVE_LINK", win_reparse),
        ("ARCHIVE_LINK", anti_item),
        (
            "ARCHIVE_DUPLICATE_PATH",
            sz_bytes(&[("parts/a", b"1"), ("parts/a", b"2")]),
        ),
        (
            "MOD_FILE_COLLISION",
            sz_bytes(&[("parts/A", b"1"), ("Parts/a", b"2")]),
        ),
        (
            "MOD_FILE_COLLISION",
            sz_bytes(&[("parts/a", b"1"), ("PARTS/A/b", b"2")]),
        ),
        (
            "ARCHIVE_DUPLICATE_PATH",
            sz_bytes(&[("parts/a", b"1"), ("parts/a/", b"")]),
        ),
        ("ARCHIVE_ENCRYPTED", encrypted_content),
        ("ARCHIVE_ENCRYPTED", encrypted_header),
        ("ARCHIVE_UNSUPPORTED", unknown_codec),
    ];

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
        r"parts\ok",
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
        let path = env.archive("bad.7z", &bytes);
        let err = env.preview(&path).await.unwrap_err();
        assert_eq!(err.code, code, "{err}");
        let req = ImportRequest {
            archive: path,
            archive_hash: Sha256::of(&bytes),
            layout: choice(Some(""), None),
            target: new_mod("bad"),
            version_label: "1".into(),
        };
        assert_eq!(env.import(req).await.unwrap_err().code, code);
    }
    env.assert_clean(0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn enforces_7z_limits_bomb_and_huge_dictionary_before_allocation() {
    let env = env().await;
    // 7z-бомба: 2 МиБ нулей сжимаются LZMA2 в несколько сотен байт.
    let zeros = vec![0u8; 1 << 20];
    let bomb = env.archive(
        "bomb.7z",
        &sz_bytes(&[("parts/a", &zeros), ("parts/b", &zeros)]),
    );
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
        let err = preview(&env.db, &bomb, limits, go).await.unwrap_err();
        assert_eq!(err.code, "ARCHIVE_TOO_LARGE", "{limits:?}: {err}");
    }

    // 1. Огромный словарь LZMA2 (1 ГиБ, prop = 38) отклоняется при дефолтных лимитах ДО выделения памяти.
    let huge_lzma2 = resign_7z_header(sz_bytes(&[("parts/a", b"hello")]), |hdr| {
        // flags=0x21 (id_size=1 | has_props=0x20), method=0x21 (LZMA2), props_len=0x01, prop=dict_bits.
        let pos = hdr
            .windows(3)
            .position(|w| w == [0x21, 0x21, 0x01])
            .expect("LZMA2 coder");
        hdr[pos + 3] = 38; // 1 GiB dictionary
    });
    let p_lzma2 = env.archive("huge_lzma2.7z", &huge_lzma2);
    assert_eq!(
        env.preview(&p_lzma2).await.unwrap_err().code,
        "ARCHIVE_TOO_LARGE"
    );

    // 2. Огромный словарь LZMA (1 ГиБ = 0x4000_0000) отклоняется ДО выделения памяти.
    let mut lzma_small = LzmaOptions::from_level(0);
    lzma_small.set_dictionary_size(64 * 1024);
    let huge_lzma = resign_7z_header(
        sz_with_methods(&[("parts/a", b"hello")], vec![lzma_small.into()], false),
        |hdr| {
            // flags=0x23 (id_size=3 | has_props=0x20), method=[0x03,0x01,0x01], props_len=0x05.
            let pos = hdr
                .windows(5)
                .position(|w| w == [0x23, 0x03, 0x01, 0x01, 0x05])
                .expect("LZMA coder");
            hdr[pos + 6..pos + 10].copy_from_slice(&(1u32 << 30).to_le_bytes());
        },
    );
    let p_lzma = env.archive("huge_lzma.7z", &huge_lzma);
    assert_eq!(
        env.preview(&p_lzma).await.unwrap_err().code,
        "ARCHIVE_TOO_LARGE"
    );

    // 3. Огромная память PPMd (1 ГиБ) отклоняется ДО выделения памяти.
    let huge_ppmd = resign_7z_header(
        sz_with_methods(
            &[("parts/a", b"hello")],
            vec![PpmdOptions::default().into()],
            false,
        ),
        |hdr| {
            let pos = hdr
                .windows(5)
                .position(|w| w == [0x23, 0x03, 0x04, 0x01, 0x05])
                .expect("PPMd coder");
            hdr[pos + 6..pos + 10].copy_from_slice(&(1u32 << 30).to_le_bytes());
        },
    );
    let p_ppmd = env.archive("huge_ppmd.7z", &huge_ppmd);
    assert_eq!(
        env.preview(&p_ppmd).await.unwrap_err().code,
        "ARCHIVE_TOO_LARGE"
    );

    // 4. Заголовок 7z заявляет next_header_size = 1 ТиБ (с валидной StartHeaderCRC) — отказ до выделения.
    let mut huge_header = sz_bytes(&[("parts/a", b"hello")]);
    huge_header[20..28].copy_from_slice(&(1u64 << 40).to_le_bytes());
    let crc = crc32fast::hash(&huge_header[12..32]);
    huge_header[8..12].copy_from_slice(&crc.to_le_bytes());
    let p_hdr = env.archive("huge_hdr.7z", &huge_header);
    assert_eq!(
        env.preview(&p_hdr).await.unwrap_err().code,
        "ARCHIVE_TOO_LARGE"
    );

    // 5. Настоящий 7z с 2 МиБ словарём отклоняется при max_memory = 1 МиБ.
    let mut opt_2m = Lzma2Options::from_level(0);
    opt_2m.set_dictionary_size(2 << 20);
    let p_2m = env.archive(
        "dict2m.7z",
        &sz_with_methods(&[("parts/a", b"hello")], vec![opt_2m.into()], false),
    );
    let err = preview(
        &env.db,
        &p_2m,
        Limits {
            max_memory: 1 << 20,
            ..default
        },
        go,
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, "ARCHIVE_TOO_LARGE");

    // 6. Нехватка места на диске.
    let req = env.request(&bomb, new_mod("a"), "1").await;
    let err = import(
        &env.workspace,
        &env.db,
        req,
        Limits {
            min_free: u64::MAX,
            ..default
        },
        go,
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, "DISK_FULL");
    env.assert_clean(0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_corrupted_7z_and_leaves_nothing() {
    let env = env().await;
    let good = sz_bytes(&[
        ("parts/a", &b"alpha-content-".repeat(64)),
        ("parts/b", &b"beta-content-".repeat(64)),
    ]);

    // 1. Обрезанный 7z (без соседнего .002 и не .001).
    let truncated = env.archive("trunc.7z", &good[..good.len() - 20]);
    assert_eq!(
        env.preview(&truncated).await.unwrap_err().code,
        "ARCHIVE_DAMAGED"
    );

    // 2. Испорчена StartHeaderCRC.
    let mut bad_start_crc = good.clone();
    bad_start_crc[8] ^= 0xFF;
    let p_start = env.archive("bad_start.7z", &bad_start_crc);
    assert_eq!(
        env.preview(&p_start).await.unwrap_err().code,
        "ARCHIVE_DAMAGED"
    );

    // 3. Испорчена NextHeaderCRC.
    let mut bad_next_crc = good.clone();
    bad_next_crc[28] ^= 0xFF;
    let p_next = env.archive("bad_next.7z", &bad_next_crc);
    assert_eq!(
        env.preview(&p_next).await.unwrap_err().code,
        "ARCHIVE_DAMAGED"
    );

    // 4. Порча сжатого потока второго файла (заголовок цел, но распаковка падает на CRC/декодере).
    let next_offset = u64::from_le_bytes(good[12..20].try_into().unwrap()) as usize;
    let mut bad_body = good.clone();
    bad_body[32 + next_offset - 2] ^= 0xFF;
    let p_body = env.archive("bad_body.7z", &bad_body);
    let req = env.request(&p_body, new_mod("damaged"), "1").await;
    assert_eq!(env.import(req).await.unwrap_err().code, "ARCHIVE_DAMAGED");
    env.assert_clean(0).await;

    // 5. Заниженный объявленный размер в заголовке 7z (реальный поток больше объявленного).
    let raw_small = sz_bytes(&[("parts/a", &[0x41u8; 64])]);
    let lying_size = resign_7z_header(raw_small, |hdr| {
        // K_CODERS_UNPACK_SIZE (0x0C) + значение 64 (0x40) -> меняем на 10 (0x0A).
        let pos = hdr
            .windows(2)
            .position(|w| w == [0x0C, 0x40])
            .expect("K_CODERS_UNPACK_SIZE");
        hdr[pos + 1] = 10;
    });
    let p_lying = env.archive("lying.7z", &lying_size);
    let req = env.request(&p_lying, new_mod("lying"), "1").await;
    assert_eq!(env.import(req).await.unwrap_err().code, "ARCHIVE_DAMAGED");
    env.assert_clean(0).await;

    // 6. Подмена архива между предпросмотром и импортом.
    let p_orig = env.archive("orig.7z", &good);
    let p_other = env.archive("other.7z", &sz_bytes(&[("parts/a", b"different")]));
    let mut req = env.request(&p_orig, new_mod("swap"), "1").await;
    req.archive = p_other;
    assert_eq!(env.import(req).await.unwrap_err().code, "ARCHIVE_CHANGED");
    env.assert_clean(0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_multivolume_7z_zip_and_rar() {
    let env = env().await;

    // 1. Многотомный 7z (.7z.001 + .7z.002): оба тома дают ARCHIVE_MULTIVOLUME.
    let full_7z = sz_bytes(&[("parts/a.dcx", &vec![0x5Au8; 8192])]);
    let split_at = full_7z.len() / 2;
    let v1 = env.archive("mod.7z.001", &full_7z[..split_at]);
    let v2 = env.archive("mod.7z.002", &full_7z[split_at..]);
    assert_eq!(
        env.preview(&v1).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );
    assert_eq!(
        env.preview(&v2).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );

    // Одинокий .001 (даже без .002 и даже с другим именем).
    let lone_v1 = env.archive("solo.001", &full_7z[..split_at]);
    assert_eq!(
        env.preview(&lone_v1).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );

    // 2. Разделённый ZIP (сигнатура PK\x07\x08 по содержимому, независимо от расширения).
    let mut spanned = b"PK\x07\x08".to_vec();
    spanned.extend_from_slice(&zip_bytes(&[("parts/a", b"1")]));
    let p_spanned = env.archive("spanned.zip", &spanned);
    assert_eq!(
        env.preview(&p_spanned).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );

    // 3. Последний том разделённого ZIP (EOCD с номером диска > 0).
    let mut split_eocd = zip_bytes(&[("parts/a", b"1")]);
    let eocd_pos = split_eocd
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .unwrap();
    split_eocd[eocd_pos + 4..eocd_pos + 6].copy_from_slice(&1u16.to_le_bytes());
    let p_eocd = env.archive("final.zip", &split_eocd);
    assert_eq!(
        env.preview(&p_eocd).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );

    // 4. Порезанный на тома ZIP (.zip.001 + .zip.002).
    let full_zip = zip_bytes(&[("parts/a", &vec![0xABu8; 4096])]);
    let zv1 = env.archive("pack.zip.001", &full_zip[..full_zip.len() / 2]);
    let zv2 = env.archive("pack.zip.002", &full_zip[full_zip.len() / 2..]);
    assert_eq!(
        env.preview(&zv1).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );
    assert_eq!(
        env.preview(&zv2).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );

    // 5. Многотомный RAR (.rar + .r00, .rar.001 + .rar.002) -> RAR_UNSUPPORTED.
    let rar_head = b"Rar!\x1A\x07\x01\x00\x00\x00\x00\x00".to_vec();
    let rv1 = env.archive("arch.rar.001", &rar_head);
    let rv2 = env.archive("arch.rar.002", b"continuation bytes");
    assert_eq!(env.preview(&rv1).await.unwrap_err().code, "RAR_UNSUPPORTED");
    assert_eq!(env.preview(&rv2).await.unwrap_err().code, "RAR_UNSUPPORTED");
    let _old_rar = env.archive("old.rar", &rar_head);
    let old_r00 = env.archive("old.r00", b"continuation bytes");
    assert_eq!(
        env.preview(&old_r00).await.unwrap_err().code,
        "RAR_UNSUPPORTED"
    );
    env.assert_clean(0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancels_7z_and_rolls_back_mid_import_failure() {
    let env = env().await;
    let big_a = vec![0x11u8; 256 * 1024];
    let big_b = vec![0x22u8; 256 * 1024];
    let path = env.archive(
        "cancel.7z",
        &sz_solid(&[("parts/a.dcx", &big_a), ("parts/b.dcx", &big_b)]),
    );

    // Отмена при хешировании.
    let err = preview(
        &env.db,
        &path,
        Limits::default(),
        |_| ControlFlow::Break(()),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, "CANCELLED");

    // Отмена посреди распаковки solid-блока.
    let req = env.request(&path, new_mod("cancel"), "1").await;
    let err = import(&env.workspace, &env.db, req, Limits::default(), |p| {
        if p.stage == Stage::Extracting && p.done > 0 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
    .await
    .unwrap_err();
    assert_eq!(err.code, "CANCELLED");
    env.assert_clean(0).await;

    // Сбой записи в БД после распаковки и переноса 7z-версии полностью откатывает папку.
    let v1_path = env.archive("v1.7z", &sz_bytes(&[("parts/a", b"old")]));
    let first = env.install(&v1_path, new_mod("mod7z"), "1").await;
    let v2_path = env.archive("v2.7z", &sz_bytes(&[("parts/a", b"new")]));
    let req = env
        .request(&v2_path, Target::ExistingMod(first.mod_id), "2")
        .await;
    let rival = ModVersion {
        id: Uuid::new_v4(),
        version_label: "2".into(),
        ..first.clone()
    };
    let (db, handle, mut injected) = (env.db.clone(), tokio::runtime::Handle::current(), false);
    let err = import(&env.workspace, &env.db, req, Limits::default(), move |p| {
        if p.stage == Stage::Extracting && !std::mem::replace(&mut injected, true) {
            handle
                .block_on(db.add_mod_version(None, &rival, &[]))
                .unwrap();
        }
        ControlFlow::Continue(())
    })
    .await
    .unwrap_err();
    assert_eq!(err.code, "ALREADY_EXISTS");
    assert_eq!(names(&env.workspace.staging_dir()), ["import.lock"]);
    let versions = names(&env.mods_dir().join(first.mod_id.to_string()));
    assert_eq!(versions, [first.id.to_string()]);
}

/// Число 7z в самой длинной записи: подходит для любого значения.
fn sz_number(value: u64) -> Vec<u8> {
    [&[0xFF][..], &value.to_le_bytes()].concat()
}

/// 7z с одним файлом и цепочкой Deflate(LZMA2(поток)): 7-Zip так не пакует, но формат допускает.
fn sz_deflate_over_lzma2(middle: &[u8], unpacked: u64) -> Vec<u8> {
    let inner = sz_bytes(&[("x", middle)]);
    let packed = u64::from_le_bytes(inner[12..20].try_into().unwrap()) as usize;
    let name: Vec<u8> = "parts/a\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let header = [
        &[0x01, 0x04, 0x06, 0x00, 0x01, 0x09][..],
        &sz_number(packed as u64),
        &[0x00, 0x07, 0x0B, 0x01, 0x00, 0x02],
        &[0x03, 0x04, 0x01, 0x08], // Deflate
        &[0x21, 0x21, 0x01, 8],    // LZMA2, словарь 64 КиБ
        &[0x00, 0x01],             // вход Deflate = выход LZMA2
        &[0x0C],
        &sz_number(unpacked),
        &sz_number(middle.len() as u64),
        &[0x00, 0x08, 0x00, 0x00, 0x05, 0x01, 0x11],
        &sz_number(name.len() as u64 + 1),
        &[0x00],
        &name,
        &[0x00, 0x00],
    ]
    .concat();
    let mut bytes = inner[..32 + packed].to_vec();
    bytes[20..28].copy_from_slice(&(header.len() as u64).to_le_bytes());
    bytes.extend(header);
    resign_7z_header(bytes, |_| ())
}

/// Промежуточный поток цепочки не виден в размере файла. Отказ даёт сама `sevenz-rust2`:
/// тест заметит, если после обновления она перестанет это делать.
#[tokio::test(flavor = "multi_thread")]
async fn refuses_bomb_hidden_in_intermediate_stream_of_7z_chain() {
    let env = env().await;
    // Пустые блоки Deflate и один блок с пятью байтами.
    let chain = |empty_blocks: usize| {
        let mut middle = [0, 0, 0, 0xFF, 0xFF].repeat(empty_blocks);
        middle.extend(b"\x01\x05\x00\xFA\xFFhello");
        sz_deflate_over_lzma2(&middle, 5)
    };
    let good = env.archive("good.7z", &chain(10));
    env.install(&good, new_mod("chain"), "1").await;
    let bomb = env.archive("bomb.7z", &chain(1 << 18));
    let err = env.preview(&bomb).await.expect_err("бомба пропущена");
    assert_eq!(err.code, "ARCHIVE_DAMAGED");
}

/// `7z -mx9` ставит словарь 256 МиБ (`LZMA2:28`) всем архивам от 256 МиБ.
#[tokio::test(flavor = "multi_thread")]
async fn accepts_dictionary_of_7zip_ultra_by_default() {
    let env = env().await;
    let ultra = resign_7z_header(sz_bytes(&[("parts/a", b"hello")]), |hdr| {
        let pos = hdr
            .windows(3)
            .position(|w| w == [0x21, 0x21, 0x01])
            .unwrap();
        hdr[pos + 3] = 32;
    });
    env.install(&env.archive("ultra.7z", &ultra), new_mod("ultra"), "1")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_7z_with_zeroed_start_header() {
    let env = env().await;
    let mut bytes = sz_bytes(&[("parts/a", b"hello")]);
    bytes[8..32].fill(0);
    let path = env.archive("unfinished.7z", &bytes);
    let err = env.preview(&path).await.expect_err("заголовок не проверен");
    assert_eq!(err.code, "ARCHIVE_DAMAGED");
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_self_extracting_archive() {
    let env = env().await;
    for archive in [
        sz_bytes(&[("parts/a", b"1")]),
        zip_bytes(&[("parts/a", b"1")]),
    ] {
        let path = env.archive("sfx.exe", &[b"MZ stub", &archive[..]].concat());
        assert_eq!(
            env.preview(&path).await.unwrap_err().code,
            "ARCHIVE_SELF_EXTRACTING"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn zip_disk_numbers_do_not_overflow() {
    let env = env().await;
    let mut bytes = zip_bytes(&[("parts/a", b"1")]);
    let eocd = bytes.len() - 22;
    bytes[eocd + 4..eocd + 8].copy_from_slice(&[0xFF, 0xFF, 1, 0]);
    let path = env.archive("disk.zip", &bytes);
    assert_eq!(
        env.preview(&path).await.unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );
}

/// Файл переписали на месте сразу после подсчёта хеша: хеш прежний, содержимое чужое.
#[tokio::test(flavor = "multi_thread")]
async fn detects_archive_rewritten_in_place_after_hashing() {
    let env = env().await;
    for (good, evil) in [
        (
            zip_bytes(&[("parts/a", b"good")]),
            zip_bytes(&[("parts/a", b"evil")]),
        ),
        (
            sz_bytes(&[("parts/a", b"good")]),
            sz_bytes(&[("parts/a", b"evil")]),
        ),
    ] {
        let path = env.archive("mod", &good);
        let req = env.request(&path, new_mod("swap"), "1").await;
        let err = import(&env.workspace, &env.db, req, Limits::default(), move |p| {
            if p.stage == Stage::Hashing && p.done == p.total {
                fs::write(&path, &evil).unwrap();
            }
            ControlFlow::Continue(())
        })
        .await
        .err();
        assert_eq!(err.expect("подмена не замечена").code, "ARCHIVE_CHANGED");
        env.assert_clean(0).await;
    }
}

/// То же, но размер и время изменения совпадают: заметить подмену можно только по содержимому.
#[tokio::test(flavor = "multi_thread")]
async fn detects_rewrite_that_keeps_size_and_modification_time() {
    let env = env().await;
    for (good, evil) in [
        (
            zip_bytes(&[("parts/a", b"good")]),
            zip_bytes(&[("parts/a", b"evil")]),
        ),
        (
            sz_bytes(&[("parts/a", b"good")]),
            sz_bytes(&[("parts/a", b"evil")]),
        ),
    ] {
        assert_eq!(good.len(), evil.len());
        let path = env.archive("mod", &good);
        let req = env.request(&path, new_mod("swap"), "1").await;
        let err = import(&env.workspace, &env.db, req, Limits::default(), move |p| {
            if p.stage == Stage::Hashing && p.done == p.total {
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                fs::write(&path, &evil).unwrap();
                let file = fs::File::options().write(true).open(&path).unwrap();
                file.set_modified(modified).unwrap();
                assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
            }
            ControlFlow::Continue(())
        })
        .await
        .err();
        assert_eq!(err.expect("подмена не замечена").code, "ARCHIVE_CHANGED");
        env.assert_clean(0).await;
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn first_volume_that_is_a_fifo_does_not_hang() {
    let env = env().await;
    let fifo = env.dir.path().join("mod.7z.001");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    assert!(made.unwrap().success());
    let path = env.archive("mod.7z.002", b"continuation bytes");
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), env.preview(&path)).await;
    if result.is_err() {
        // Отпускаем зависший поток, иначе тест не завершится.
        drop(fs::OpenOptions::new().write(true).open(&fifo));
    }
    assert_eq!(
        result.expect("импорт завис").unwrap_err().code,
        "ARCHIVE_MULTIVOLUME"
    );
}
