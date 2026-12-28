//! Сверка, сохранённые копии и удаление, которое не должно выйти за границу.
#![cfg(unix)]
use er_core::{FileRole, ModFile, Sha256};
use er_storage::{
    KeptOwner, Locations, Workspace, kept_copies, remove_dir_bounded, remove_kept, verified_bytes,
    verify_files,
};
use std::{
    fs,
    io::Write,
    os::unix::fs::symlink,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

fn workspace(root: &Path) -> Workspace {
    Workspace::open(Locations {
        data: root.join("data"),
        config: root.join("config"),
        cache: root.join("cache"),
        library: root.join("data"),
    })
    .unwrap()
}

#[test]
fn kept_copies_are_listed_with_size_and_removed_one_by_one() {
    let root = tempfile::tempdir().unwrap();
    let ws = workspace(root.path());
    let (version, profile) = (Uuid::new_v4(), Uuid::new_v4());
    let damaged = ws
        .staging_dir()
        .join(format!("damaged-{version}-{}", Uuid::new_v4()));
    fs::create_dir_all(damaged.join("package")).unwrap();
    fs::write(damaged.join("package/a"), "12345").unwrap();
    let outside = root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep"), "0123456789").unwrap();
    symlink(&outside, damaged.join("link")).unwrap();
    let own = ws.profile_dir(profile);
    let config = own.join(format!("changed-config-{}", Uuid::new_v4()));
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("mod.ini"), "123").unwrap();
    // Это не отложенные копии: журнал импорта, рабочие настройки, чужая папка и ссылка.
    fs::create_dir_all(ws.staging_dir().join("import-notes")).unwrap();
    fs::create_dir_all(ws.staging_dir().join("damaged-notes")).unwrap();
    fs::create_dir_all(own.join("runtime-workspace")).unwrap();
    symlink(&outside, own.join("changed-config-link")).unwrap();

    let list = kept_copies(&ws).unwrap();
    let mut seen: Vec<_> = list.iter().map(|c| (c.owner, c.size)).collect();
    seen.sort_by_key(|(_, size)| *size);
    let expected = [
        (KeptOwner::Profile(profile), 3),
        (KeptOwner::Version(version), 5),
    ];
    assert_eq!(seen, expected);
    let first = list.iter().find(|c| c.path == damaged).unwrap();
    remove_kept(first).unwrap();
    assert!(!damaged.exists() && config.exists());
    assert_eq!(fs::read(outside.join("keep")).unwrap(), b"0123456789");
    assert_eq!(kept_copies(&ws).unwrap().len(), 1);
}

/// Замер полной сверки. Данные создаются во временной папке (`TMPDIR`) и удаляются в конце.
/// `VERIFY_GB=4 cargo test --release -p er-storage --test integrity -- --ignored --nocapture`
#[test]
#[ignore = "пишет несколько гигабайт"]
fn measure_full_verification() {
    let gb: u64 = std::env::var("VERIFY_GB").map_or(4, |n| n.parse().unwrap());
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("mods/mod/version");
    // Половина объёма — крупные архивы игры, половина — файлы по мегабайту.
    let sizes = (0..gb * 2)
        .map(|_| 256 << 20)
        .chain((0..gb * 512).map(|_| 1 << 20));
    let mut seed = 1_u64;
    let mut block = vec![0_u8; 1 << 20];
    let mut files = vec![];
    for (i, size) in sizes.enumerate() {
        let name = format!("package/{:02}/{i}", i % 50);
        let path = dir.join(&name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(&path).unwrap();
        for _ in 0..size >> 20 {
            // Несжимаемые данные: иначе файловая система сожмёт их и чтение будет быстрее настоящего.
            for word in block.as_chunks_mut::<8>().0 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                *word = seed.to_le_bytes();
            }
            file.write_all(&block).unwrap();
        }
        file.sync_all().unwrap();
        files.push(ModFile {
            original_path: name.clone(),
            managed_path: name,
            content_hash: Sha256::read(fs::File::open(&path).unwrap()).unwrap(),
            size,
            role: FileRole::Package,
        });
    }
    let total: u64 = files.iter().map(|f| f.size).sum();
    for (label, cold) in [("из кэша", false), ("с диска", true), ("с диска", true)]
    {
        if cold {
            for file in &files {
                let status = std::process::Command::new("dd")
                    .arg(format!("if={}", dir.join(&file.managed_path).display()))
                    .args(["iflag=nocache", "count=0", "status=none"])
                    .status();
                assert!(status.unwrap().success());
            }
        }
        let (start, before) = (Instant::now(), verified_bytes());
        assert!(verify_files(&dir, &files).unwrap().intact());
        let took = start.elapsed().as_secs_f64();
        assert!(verified_bytes() - before >= total);
        println!(
            "{gb} ГБ, файлов {}, {label}: {took:.1} с, {:.0} МБ/с",
            files.len(),
            total as f64 / took / 1e6
        );
    }
}

#[test]
fn removal_does_not_follow_a_directory_swapped_during_the_walk() {
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let parent = root.path().join("staging");
    for round in 0..5 {
        // Те же имена, что в библиотеке: обход мог прочитать список до подмены.
        for i in 0..20 {
            fs::write(outside.join(i.to_string()), "чужое").unwrap();
        }
        let tree = parent.join(format!("job-{round}"));
        let dirs: Vec<_> = (0..200).map(|i| tree.join(format!("d{i:03}"))).collect();
        for dir in &dirs {
            fs::create_dir_all(dir).unwrap();
            for i in 0..20 {
                fs::write(dir.join(i.to_string()), "x").unwrap();
            }
        }
        let moved = root.path().join(format!("moved-{round}"));
        fs::create_dir(&moved).unwrap();
        thread::scope(|s| {
            s.spawn(|| {
                // Первая исчезнувшая папка значит, что обход уже видел остальные.
                while dirs.iter().all(|d| d.exists()) {
                    thread::sleep(Duration::from_micros(20));
                }
                for (i, dir) in dirs.iter().enumerate() {
                    if fs::rename(dir, moved.join(i.to_string())).is_ok() {
                        let _ = symlink(&outside, dir);
                    }
                }
            });
            // Ошибка из-за вмешательства допустима, потеря чужих файлов — нет.
            let _ = remove_dir_bounded(&tree, &parent);
        });
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 20, "раунд {round}");
        let _ = remove_dir_bounded(&tree, &parent);
        assert_eq!(
            fs::read_dir(&outside).unwrap().count(),
            20,
            "повтор {round}"
        );
    }
}
