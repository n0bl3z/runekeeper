//! Ручной путь и проверка файлов игры.
mod common;

use std::fs;

use common::*;
use er_core::{InstallationStatus, Sha256, SourceKind};
use er_platform::inspect;

#[test]
fn accepts_folder_game_folder_and_exe() {
    let fx = Fixture::new();
    let top = fx.root.join("Мои игры/ELDEN RING №1");
    game_files(&top.join("Game"));
    let exe = top.join("Game/eldenring.exe");
    for path in [
        top.clone(),
        top.join("Game"),
        exe.clone(),
        top.join("Game/../Game"),
    ] {
        let found = inspect(&path).unwrap();
        let game = found.installation;
        assert!(found.issues.is_empty(), "{:?}", found.issues);
        assert_eq!(game.exe_path, exe);
        assert_eq!(game.game_root, top.join("Game"));
        assert_eq!(game.version.as_deref(), Some("2.7.0.1"));
        assert_eq!(game.exe_hash, Some(Sha256::of(&fs::read(&exe).unwrap())));
        assert_eq!(game.regulation_hash, Some(Sha256::of(b"regulation")));
        assert_eq!(game.source_kind, SourceKind::Manual);
        assert_eq!(game.status, InstallationStatus::Configured);
        game.validate().unwrap();
    }
}

#[test]
fn rejects_wrong_files_with_distinct_codes() {
    let fx = Fixture::new();
    let root = fx.root.join("Game");
    game_files(&root);
    let exe_path = root.join("eldenring.exe");
    let mut dll = exe(AMD64, "ELDEN RING", [1, 0, 0, 0]);
    dll[64 + 4 + 18 + 1] |= 0x20;
    for (bytes, code) in [
        (b"#!/bin/sh".to_vec(), "EXE_NOT_PE64"),
        (Vec::new(), "EXE_NOT_PE64"),
        (exe(0xAA64, "ELDEN RING", [1, 0, 0, 0]), "EXE_NOT_PE64"),
        (dll, "EXE_NOT_PE64"),
        (exe(AMD64, "Notepad", [1, 0, 0, 0]), "EXE_NOT_ELDEN_RING"),
        (
            exe(AMD64, "ELDEN RING NIGHTREIGN", [1, 0, 0, 0]),
            "EXE_NOT_ELDEN_RING",
        ),
    ] {
        write(&exe_path, bytes);
        assert_eq!(inspect(&root).unwrap_err().code, code);
    }

    write(root.join("start_protected_game.exe"), "");
    let launcher = inspect(&root.join("start_protected_game.exe"));
    assert_eq!(launcher.unwrap_err().code, "EXE_WRONG_NAME");
    fs::remove_file(&exe_path).unwrap();
    assert_eq!(inspect(&root).unwrap_err().code, "GAME_NOT_FOUND");
    fs::create_dir(&exe_path).unwrap();
    assert_eq!(inspect(&root).unwrap_err().code, "GAME_UNREADABLE");
    let nowhere = inspect(&fx.root.join("нет такой"));
    assert_eq!(nowhere.unwrap_err().code, "GAME_NOT_FOUND");
}

#[test]
fn incomplete_game_is_kept_as_unsupported() {
    let fx = Fixture::new();
    game_files(&fx.root);
    fs::remove_file(fx.root.join("regulation.bin")).unwrap();
    fs::remove_file(fx.root.join("Data2.bdt")).unwrap();
    let found = inspect(&fx.root).unwrap();
    assert_eq!(found.installation.status, InstallationStatus::Unsupported);
    assert_eq!(found.installation.regulation_hash, None);
    assert_eq!(found.issues.len(), 1);
    assert_eq!(found.issues[0].code, "GAME_INCOMPLETE");
    assert_eq!(found.issues[0].detail, "regulation.bin, Data2.bdt");
}

/// Повреждённый EXE должен давать ошибку, а не панику.
#[test]
fn damaged_exe_never_panics() {
    let fx = Fixture::new();
    game_files(&fx.root);
    let path = fx.root.join("eldenring.exe");
    let good = fs::read(&path).unwrap();
    for i in 0..good.len() {
        for value in [0, 0x7F, 0xFF] {
            let mut bad = good.clone();
            bad[i] = value;
            fs::write(&path, bad).unwrap();
            let _ = inspect(&fx.root);
        }
        fs::write(&path, &good[..i]).unwrap();
        let _ = inspect(&fx.root);
    }
}
