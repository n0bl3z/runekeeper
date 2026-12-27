use std::{env, fs, path::PathBuf, process::ExitCode};

use er_launch::{Blocker, LaunchPlan, TestBackend};

fn plan() -> Result<LaunchPlan, Blocker> {
    let mut args = env::args_os().skip(1);
    let file = match (args.next(), args.next(), args.next()) {
        (Some(mode), Some(path), None) if mode == "dry-run" => PathBuf::from(path),
        _ => {
            return Err(Blocker::new(
                "USAGE",
                "Ожидается режим dry-run и путь к фикстуре",
                "argv",
                "er-launch dry-run <fixture.toml>",
            ));
        }
    };
    let input = fs::read_to_string(file).map_err(|e| {
        Blocker::new(
            "FIXTURE_IO",
            "Не удалось прочитать фикстуру",
            e,
            "Проверьте путь, права доступа и UTF-8",
        )
    })?;
    TestBackend::prepare(&input)
}

fn main() -> ExitCode {
    match plan() {
        Ok(plan) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&plan).expect("JSON плана")
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", serde_json::to_string(&error).expect("JSON ошибки"));
            ExitCode::FAILURE
        }
    }
}
