//! Удаление не должно выйти за границу, даже если папку подменили во время обхода.
#![cfg(unix)]
use er_storage::remove_dir_bounded;
use std::{fs, os::unix::fs::symlink, thread, time::Duration};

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
