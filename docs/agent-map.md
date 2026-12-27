# Карта проекта

Читать сначала: `AGENTS.md` → `docs/SPEC.md` → `docs/STATUS.md`, `NEXT.md`, `DECISIONS.md`.

| Путь | Что там |
|---|---|
| `Cargo.toml`, `rust-toolchain.toml` | workspace и версия Rust |
| `crates/er-launch/src/lib.rs`, `src/main.rs` | план и TOML для ME3 v0.14.0, CLI dry-run без запуска |
| `crates/er-launch/fixtures/`, `crates/er-launch/tests/dry_run.rs` | виртуальная установка, эталон профиля и тесты CLI |
| `docs/adr/0001-me3.md`, `docs/testing/` | проверка релиза A02, протокол A03 и матрица совместимости |
| `apps/desktop/src-tauri/src/main.rs` | точка входа Tauri; команд IPC пока нет |
| `apps/desktop/src-tauri/tauri.conf.json` | окно, CSP, сборка |
| `apps/desktop/src-tauri/capabilities/default.json` | разрешения (пусто) |
| `apps/desktop/src-tauri/tests/config.rs` | охраняет заголовок окна и пустые разрешения |
| `apps/desktop/src/App.svelte` | корневой компонент (пустой), тест рядом в `App.test.ts` |
| `.github/workflows/ci.yml` | UI и Rust на Linux и Windows; ещё не запускался |
| `docs/ui-reference/` | макеты; не менять |

Команды — в `README.md`. Граф SpannerCG не построен.
