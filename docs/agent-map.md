# Карта проекта

Читать сначала: `AGENTS.md` → `docs/SPEC.md` → `docs/STATUS.md`, `NEXT.md`, `DECISIONS.md`.

| Путь | Что там |
|---|---|
| `Cargo.toml`, `rust-toolchain.toml` | workspace и версия Rust |
| `crates/er-core/src/` | модели и правила (`model.rs`), ключи путей мода (`mod_path.rs`), ошибка с кодом (`error.rs`) |
| `crates/er-storage/src/` | папки приложения (`workspace.rs`), SQLite (`db.rs`), пути без потерь (`path_blob.rs`) |
| `crates/er-storage/migrations/`, `crates/er-storage/tests/` | схема; тесты открытия (`open.rs`) и записей (`records.rs`) |
| `crates/er-launch/src/lib.rs`, `src/main.rs` | план и TOML для ME3 v0.14.0, CLI dry-run без запуска |
| `crates/er-launch/fixtures/`, `crates/er-launch/tests/dry_run.rs` | виртуальная установка, эталон профиля и тесты CLI |
| `docs/adr/0001-me3.md`, `docs/testing/` | проверка релиза A02, протокол A03 и матрица совместимости |
| `apps/desktop/src-tauri/src/main.rs` | точка входа Tauri; команд IPC пока нет |
| `apps/desktop/src-tauri/tauri.conf.json` | окно, CSP, сборка |
| `apps/desktop/src-tauri/capabilities/default.json` | разрешения (только шапка окна) |
| `apps/desktop/src-tauri/tests/config.rs` | охраняет заголовок окна и список разрешений |
| `apps/desktop/src/App.svelte` | каркас и выбор экрана; тест рядом в `App.test.ts` |
| `apps/desktop/src/screens/` | по файлу на раздел, карточка мода, первый запуск |
| `apps/desktop/src/components/` | общие компоненты, описаны в `docs/DESIGN.md` |
| `apps/desktop/src/lib/api/` | `types.ts` — контракт с ядром, `mock.ts` — демо-данные, `index.ts` — точка подмены |
| `apps/desktop/src/lib/app.svelte.ts` | общее состояние и `act()` для изменений |
| `apps/desktop/src/lib/i18n/ru.ts` | все строки интерфейса |
| `apps/desktop/src/styles/tokens.css` | цвета, кегли, отступы |
| `apps/desktop/e2e/ui.mjs` | проверка собранного UI в Chromium и снимки |
| `docs/DESIGN.md`, `docs/ui-screenshots/` | правила дизайна и снимки экранов |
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

Команды — в `README.md`. Граф SpannerCG не построен.
