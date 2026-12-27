//! Печатает найденные установки и среды. Ничего не пишет и не запускает.
//! `cargo run -p er-platform --example discover [-- <папка игры или eldenring.exe>]`
use std::{env, path::Path, process::ExitCode};

use er_core::{Error, Result};
use er_platform::{Found, Sources, discover, inspect};

/// Домашняя папка заменяется на `~`, чтобы вывод можно было показать другим.
fn show(text: impl ToString) -> String {
    let text = text.to_string();
    match env::home_dir().filter(|home| home.parent().is_some()) {
        Some(home) => text.replace(&*home.to_string_lossy(), "~"),
        None => text,
    }
}

fn path(path: Option<&Path>) -> String {
    path.map_or("нет".into(), |path| show(path.display()))
}

fn issues(issues: &[Error]) {
    for issue in issues {
        println!("    ! {}", show(issue));
        println!("      {}", issue.fix);
    }
}

fn game(found: &Found) {
    let game = &found.installation;
    println!("  [{}] {}", game.status.as_str(), game.display_name);
    println!("    источник: {}", game.source_kind.as_str());
    println!("    папка: {}", path(Some(&game.game_root)));
    println!(
        "    версия EXE: {}",
        game.version.as_deref().unwrap_or("неизвестна")
    );
    for (name, hash) in [
        ("eldenring.exe", game.exe_hash),
        ("regulation.bin", game.regulation_hash),
    ] {
        println!(
            "    {name}: {}",
            hash.map_or("нет".into(), |hash| hash.to_string())
        );
    }
    issues(&found.issues);
}

fn run() -> Result<()> {
    let manual = env::args_os().nth(1).map(|arg| inspect(Path::new(&arg)));
    let manual = manual.transpose()?;
    let known: Vec<_> = manual.iter().map(|f| f.installation.clone()).collect();
    let found = discover(&Sources::system()?, &known, &[]);

    println!("Клиенты Steam:");
    for client in &found.clients {
        println!(
            "  {} (Flatpak: {})",
            path(Some(&client.dir)),
            if client.flatpak { "да" } else { "нет" }
        );
        for library in &client.libraries {
            println!("    библиотека: {}", path(Some(library)));
        }
    }
    println!("Установки: {}", found.installations.len());
    found.installations.iter().for_each(game);
    println!("Среды (кандидаты): {}", found.runners.len());
    for runner in &found.runners {
        println!(
            "  [{}] {}: {}, {}, runtime: {}",
            runner.status.as_str(),
            runner.name,
            runner.version.as_deref().unwrap_or("версия неизвестна"),
            path(runner.path.as_deref()),
            runner.steam_runtime.as_deref().unwrap_or("нет")
        );
        issues(&runner.issues);
    }
    println!("Prefix (кандидаты): {}", found.prefixes.len());
    for prefix in &found.prefixes {
        println!(
            "  {} {}, данные игры: {}",
            prefix.kind.as_str(),
            path(Some(&prefix.path)),
            if prefix.has_game_data {
                "есть"
            } else {
                "нет"
            }
        );
    }
    println!("Подходит ли среда:");
    for game in &found.installations {
        for runner in &found.runners {
            let prefix = found
                .prefixes
                .iter()
                .find(|p| p.kind == runner.kind && p.steam_dir == runner.steam_dir);
            let Ok(runtime) = runner.runtime(prefix) else {
                continue;
            };
            let result = found.assess(&game.installation, &runtime);
            let codes: Vec<_> = result.reasons.iter().map(|r| r.code).collect();
            println!(
                "  [{}] {}: {}",
                result.status.as_str(),
                runner.name,
                codes.join(", ")
            );
        }
    }
    println!("Замечания: {}", found.issues.len());
    issues(&found.issues);
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}\n{}", show(&error), error.fix);
            ExitCode::FAILURE
        }
    }
}
