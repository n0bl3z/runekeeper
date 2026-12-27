# Карта проекта

Читать сначала: `AGENTS.md` → `docs/SPEC.md` → `docs/STATUS.md`, `NEXT.md`, `DECISIONS.md`.

| Путь | Что там |
|---|---|
| `Cargo.toml`, `rust-toolchain.toml` | workspace и версия Rust |
| `crates/er-core/src/` | модели и правила (`model.rs`), ключи путей мода (`mod_path.rs`), ошибка с кодом (`error.rs`) |
| `crates/er-storage/src/` | папки приложения (`workspace.rs`), SQLite (`db.rs`), пути без потерь (`path_blob.rs`) |
| `crates/er-storage/migrations/`, `crates/er-storage/tests/` | схема; тесты открытия (`open.rs`) и записей (`records.rs`) |
| `crates/er-platform/src/` | поиск и сохранение (`discovery.rs`), Steam (`steam.rs`), Proton/Wine/prefix (`runtime.rs`), проверка игры (`game.rs`), разбор VDF (`vdf.rs`) и PE (`pe.rs`) |
| `crates/er-platform/tests/`, `examples/discover.rs` | фикстуры Steam и EXE в `tests/common`; пример печатает найденное и ничего не пишет |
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

## Хранилище: для B02–B04

```rust
let workspace = Workspace::open(Locations::system()?)?; // в тестах — Locations из временной папки
let db = Storage::open(&workspace.db_path()).await?;    // при выходе db.close().await
```

Все методы возвращают `er_core::Error`; различать ошибки по `code`. `save_*` добавляет запись или обновляет её по `id`. Удаление записи не трогает файлы на диске. Используемую запись удалить нельзя: `REFERENCE_VIOLATION`.

- **B02:** `save_installation`, `installations`, `delete_installation`; то же для `runtime`. `exe_path` уникален побайтово, поэтому путь сначала нормализовать, а при повторном поиске брать `id` существующей записи.
- **B03:** `ensure_space` → распаковка в `staging_dir()` → `fs::rename` в `mod_version_dir()` → `add_mod_version(new_mod, version, files)`. Если запись в БД не удалась, папку версии удаляет импорт; папка без записи после сбоя — мусор. Родительскую `mods/<mod_id>` создаёт импорт.
- **Пути файлов мода:** `managed_path` — относительно папки версии, с `/`. Чтобы конфликты находились между модами, раскладка должна быть одинаковой: `package/…` для пакетов, `natives/…` для DLL. `normalized_key` проверяет путь перед записью на диск, `index_files` находит совпадения без учёта регистра. Повтор архива ищет `versions_by_archive`.
- **B04:** `save_profile`, `profiles`, `profile`, `delete_profile`, `create_snapshot`, `snapshots`, `save_engine_version`, `engine_versions`. Порядок `Profile.mods` и есть приоритет. Профиль перезаписывается целиком, поэтому правки одного профиля выполнять по очереди. Для запроса конфликтов есть индекс `mod_files(normalized_key)`.

## Поиск игры: `er-platform`

- `refresh(&db, Sources::system()?)` ищет и сохраняет установки, пропавшие помечает `missing`. `add_manual(&db, path)` добавляет папку или `eldenring.exe`. `discover` и `inspect` делают то же без БД, но блокируют поток.
- `Discovery::runners` и `prefixes` — кандидаты. Среду строит `runner.runtime(prefix)` после выбора пользователя, сохраняет `save_runtime`. Для Wine вручную — `wine_runner` и `wine_prefix`.
- `Discovery::assess(game, runtime)` возвращает состояние пары и причины. Замечания везде имеют тип `er_core::Error`, различать по `code`.
- `prefix_path` — папка с `drive_c` (для Proton `compatdata/<id>/pfx`), `runner_path` — скрипт `proton` или файл `wine`, `game_root` — папка с `eldenring.exe`.

Команды — в `README.md`. Граф SpannerCG не построен.
