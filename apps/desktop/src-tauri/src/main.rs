// Без этого релизная сборка на Windows открывает лишнее окно консоли.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod commands;
mod core;
mod engine;
mod mcp;
mod overhaul;
mod own_proxy;
mod play;
mod proton;
mod recipes;
mod safe_mode;
mod settings;
#[cfg(test)]
mod tests;
mod versions;
mod views;

use tauri::{Manager, RunEvent};

fn main() {
    // Сервер для ИИ-агента: без окна, протокол идёт через stdin и stdout.
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "mcp") {
        std::process::exit(mcp::run());
    }
    commands::register(tauri::Builder::default().plugin(tauri_plugin_dialog::init()))
        .build(tauri::generate_context!())
        .expect("не удалось запустить приложение Runekeeper")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<commands::App>().close());
            }
        });
}
