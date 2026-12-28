# Карта проекта

Читать сначала: `AGENTS.md` → `docs/SPEC.md` → `docs/STATUS.md`, `NEXT.md`, `DECISIONS.md`.

| Путь | Что там |
|---|---|
| `Cargo.toml`, `rust-toolchain.toml` | workspace и версия Rust |
| `crates/er-core/src/` | модели и правила (`model.rs`), правки профиля (`profile.rs`), правила конфликтов (`conflict.rs`), ключи путей мода (`mod_path.rs`), ошибка с кодом (`error.rs`) |
| `crates/er-storage/src/` | папки приложения (`workspace.rs`), SQLite (`db.rs`), профили, зависимости и данные для UI (`profiles.rs`), копия перед миграцией (`backup.rs`), пути без потерь (`path_blob.rs`) |
| `crates/er-storage/migrations/`, `crates/er-storage/tests/` | схема; тесты открытия (`open.rs`), записей (`records.rs`), профилей и замер (`profiles.rs`), миграции (`migration.rs`) |
| `crates/er-core/src/dependency.rs` | DependencyResolver: диапазоны версий, условия, план, циклы, кого затронет выключение |
| `crates/er-core/src/search.rs` | поиск причины в safe mode: следующий шаг вычисляется из ответов |
| `crates/er-storage/src/safe_mode.rs`, `migrations/0007_safe_mode.sql` | копия профиля, ход поиска и ответы |
| `crates/er-launch/src/session/safe_mode.rs`, `tests/session/safe_mode.rs` | создание и уборка копии; полный цикл и сбои |
| `crates/er-storage/src/save_backups.rs`, `migrations/0003_save_backups.sql` | записи о резервных копиях сохранений |
| `crates/er-providers/src/` | общий слой архивов ZIP/7z и отказ RAR (`archive/{mod,zip_fmt,sevenz_fmt}.rs`), раскладка (`layout.rs`), предпросмотр, импорт и уборка (`import.rs`), мастер O02 (`managed/`) |
| `crates/er-providers/tests/` | угрозы, сбои, повтор и версии ZIP (`import.rs`), 7z/RAR/многотомные/словари (`archives.rs`), мастер O02 (`managed.rs`) |
| `crates/er-platform/src/` | поиск и сохранение (`discovery.rs`), Steam (`steam.rs`), Proton/Wine/prefix (`runtime.rs`), проверка игры (`game.rs`), разбор VDF (`vdf.rs`) и PE (`pe.rs`) |
| `crates/er-platform/src/env.rs` | `host_command`: единственный способ запустить внешнюю программу, убирает переменные AppImage |
| `crates/er-platform/tests/`, `examples/discover.rs` | фикстуры Steam и EXE в `tests/common`; пример печатает найденное и ничего не пишет |
| `crates/er-launch/src/lib.rs`, `src/main.rs` | план и TOML для ME3 v0.14.0, CLI dry-run без запуска |
| `crates/er-launch/src/input.rs`, `tests/profile_input.rs` | профиль из БД → вход плана или причины отказа |
| `crates/er-launch/src/saves/`, `tests/saves.rs` | `SaveManager`: поиск аккаунтов, бэкап, проверка, ротация, атомарное восстановление, изоляция, тесты отказов и обезличивания |
| `crates/er-launch/src/session/` | запуск: проверки и план (`preflight.rs`), сессия и восстановление (`mod.rs`), поиск процесса игры (`process.rs`), журнал без личных данных (`log.rs`) |
| `crates/er-launch/src/session/close.rs`, `window.rs`, `tests/session/close.rs` | закрытие игры и признак зависания при выходе; тесты на поддельной игре |
| `crates/er-launch/tests/session.rs` | полный цикл на поддельных ME3 и игре, падения лаунчера через `abort` |
| `crates/er-storage/src/sessions.rs`, `migrations/0004_launch_sessions.sql` | записи сессий и запрет менять профиль во время игры |
| `crates/er-launch/fixtures/`, `crates/er-launch/tests/dry_run.rs` | виртуальная установка, эталон профиля и тесты CLI |
| `docs/adr/0001-me3.md`, `docs/testing/` | проверка релиза A02, протокол A03 и матрица совместимости |
| `apps/desktop/src-tauri/src/core.rs` | операции приложения поверх crates, без Tauri: игра, профили, моды, диагностика |
| `apps/desktop/src-tauri/src/play.rs` | то же для ME3, запуска, сессий, лога и копий сохранений |
| `apps/desktop/src-tauri/src/overhaul.rs` | мастер большого мода, сборка из установленного, назначение, цель дополнения, сравнение основ, причины из манифеста |
| `apps/desktop/src-tauri/src/safe_mode.rs` | связи модов, план зависимостей и безопасный режим для окна |
| `apps/desktop/src-tauri/src/recipes.rs` | предпросмотр и сохранение чужого рецепта |
| `apps/desktop/src-tauri/src/tests/overhaul.rs` | то же на вымышленных релизах; их же берёт gate |
| `apps/desktop/src-tauri/src/mcp.rs`, `mcp/plan.rs` | сервер `runekeeper mcp`: доступ, инструменты поверх `Core`; планы в два шага и согласие ([MCP.md](MCP.md)) |
| `apps/desktop/src-tauri/src/agent.rs` | то же со стороны окна: доступ, строки подключения, журнал, `agent_state` |
| `crates/er-storage/src/agent.rs`, `migrations/0013_agent.sql` | журнал агента и запросы согласия, общие для процессов |
| `apps/desktop/src-tauri/src/tests/play/mcp.rs`, `tests/mcp.rs` | протокол на поддельной игре рядом со вторым ядром; сам бинарник без дисплея |
| `apps/desktop/src-tauri/src/engine.rs` | адрес, хеш, загрузка и распаковка закреплённой ME3 |
| `apps/desktop/src-tauri/src/commands.rs` | команды, события, системный диалог, открытие ядра |
| `apps/desktop/src-tauri/src/views.rs`, `settings.rs` | ответы команд; `config/settings.json` |
| `apps/desktop/src-tauri/src/tests.rs`, `tests/play.rs` | путь пользователя, ошибки, IPC; запуск, сохранения и установка ME3 на подделках; `write_fixture` готовит папку для ручной проверки и gate |
| `apps/desktop/src-tauri/tauri.conf.json` | окно, CSP, сборка |
| `apps/desktop/src-tauri/capabilities/default.json` | разрешения: шапка окна и подписка на события |
| `apps/desktop/src-tauri/tests/config.rs` | охраняет заголовок окна и список разрешений |
| `apps/desktop/src/App.svelte` | каркас и выбор экрана; тест рядом в `App.test.ts` |
| `apps/desktop/src/screens/` | по файлу на раздел, карточка мода, первый запуск |
| `apps/desktop/src/components/` | общие компоненты, описаны в `docs/DESIGN.md` |
| `apps/desktop/src/lib/api/` | `types.ts` — контракт, `tauri.ts` — команды ядра, `mock.ts` — демо для браузера и тестов, `index.ts` — выбор между ними |
| `apps/desktop/src/lib/app.svelte.ts` | общее состояние и `act()` для изменений |
| `apps/desktop/src/lib/text.ts` | текст ошибки и замечания по коду |
| `apps/desktop/src/App.tauri.test.ts` | интерфейс поверх подменённых команд Tauri |
| `apps/desktop/src/lib/i18n/ru.ts` | все строки интерфейса |
| `apps/desktop/src/styles/tokens.css` | цвета, кегли, отступы |
| `apps/desktop/e2e/ui.mjs` | проверка собранного UI в Chromium и снимки; `--matrix` — все экраны во всех размерах и масштабах, `UI_PORT` — если порт занят |
| `apps/desktop/e2e/gate.py` | gate MVP, сбои, большие моды (`overhaul`), версии (`versions`), импорт (`import`), безопасный режим (`safemode`), закрытие игры (`close`, `hang`): release-сборка под Xvfb в песочнице |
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
- **B03 (готов):** `er_providers::preview` → выбор пользователя, если `recommended` пуст (`ImportPreview::layout(&choice)` пересчитывает файлы) → `import`. `recover` вызвать при старте приложения. Отмена и прогресс — через замыкание `progress`. Вызывать внутри runtime tokio.
- **Пути файлов мода:** `managed_path` — относительно папки версии, с `/`. Чтобы конфликты находились между модами, раскладка должна быть одинаковой: `package/…` для пакетов, `natives/…` для DLL и файлов рядом с ними, `extra/…` для документации и прочего, что в игру не передаётся. `normalized_key` проверяет путь перед записью на диск, `index_files` находит совпадения без учёта регистра. Повтор архива ищет `versions_by_archive`.
- **B04:** `save_profile`, `profiles`, `profile`, `delete_profile`, `create_snapshot`, `snapshots`, `save_engine_version`, `engine_versions`. Порядок `Profile.mods` и есть приоритет. `save_profile` перезаписывает профиль целиком, поэтому существующий менять через `edit_profile`.

## Профили и конфликты: для B05 и B06

```rust
let mut profile = Profile::new(name, installation_id, runtime_id, ProfileMode::Modded);
profile.engine_version_id = Some(engine_id);              // можно оставить None и выбрать позже
db.save_profile(&profile).await?;
db.edit_profile(id, |p| p.add_mod(mod_id, version_id, true)).await?;
db.edit_profile(id, |p| p.set_load_order(&mod_ids)).await?; // все моды профиля, включая выключенные

let snapshot = db.create_snapshot(id).await?;
let ready = prepare_launch(&db, &workspace, &snapshot.manifest()?.profile).await?;
if let Some(input) = ready.input { let plan = input.plan()?; } // иначе причины в ready.issues
```

- **`prepare_launch` — не разрешение на запуск.** Он не проверяет файлы игры, сейв, активную сессию и то, знает ли Steam игру. Всё это делает `Launcher::preflight`, который вызывает его сам. Vanilla здесь получает отказ, потому что ME3 для неё не нужен.
- **`EngineVersion::path`** — папка распакованного дистрибутива ME3, внутри неё `bin/me3`. `target` — `linux-amd64` или `windows-amd64`, `artifact_hash` — SHA-256 архива.
- **`analyze_profile(&profile)`** принимает и несохранённый профиль: для `previewInstall` добавить мод в копию в памяти.
- **`set_dependencies`** вызывает только правка связей на странице мода (`safe_mode.rs`): импорт зависимостей не знает. Если `mod_id` пуст, обязательная зависимость считается отсутствующей, а несовместимость не проверяется.
- **Удаление профиля** убирает запись, снапшоты и историю сессий. Папка `profile_dir`, моды и резервные копии с их записями остаются, об этом нужно сказать пользователю. Профиль незавершённой сессии нельзя изменить или удалить: `PROFILE_IN_SESSION`.

## Приложение: команды и события

- Ядро открывает первая команда (`App::core`), после ошибки следующая команда пробует снова.
- `get_app_info` запускает поиск игры в фоне, по окончании приходит событие `installation/changed`.
- Долгие команды (`inspect_archive`, `install_mod`, `install_mods`) возвращают результат, а ход шлют событием `task/progress` с `id` архива. `cancel_task(id)` завершает их ошибкой `CANCELLED`.
- Путь к файлу или папке окно не передаёт: диалог открывает Rust, окно получает номер архива.
- `get_app_info` до ответа вызывает `recover_sessions`; завершённые им сессии приходят в `finished`.
- **События сессии:** `session/state` с `SessionView` на каждое записанное состояние, `recovery/required` — если нужно действие. Интерфейс хранит незавершённые сессии в `app.sessions`, `app.lockReason(profileId)` объясняет, почему профиль закрыт, компонент `Locked` выключает поля внутри себя.
- **Замечания** (`IssueView`) несут `actions`, кнопки по ним рисует `IssueActions.svelte`.
- **Установка ME3:** `get_engine` → `install_engine`, ход в `task/progress` с `id` из `get_engine`, отмена через `cancel_task`.
- **Лишние копии:** `plan_retention` возвращает номера, `remove_backups(ids)` удаляет ровно их, кроме закреплённых.
- Среда из поиска (`Scan::candidates`) попадает в БД, когда её выбрали в профиле.
- Код замечания относит к разделу диагностики `section()` в `core.rs`. Новый код без строки там попадёт в «Среду запуска».

Отличия данных ядра от `types.ts` закрыты в `views.rs` и `tauri.ts`:

| В `types.ts` | В ядре |
|---|---|
| `Issue.id`, `subject`, `code`, `modIds` | `Issue`: `detail` вместо `subject`, `id` нет, есть список `files`; коды сверх `IssueCode` — в `conflict.rs` и `input.rs` |
| `severity` строчными | `INFO`, `WARNING`, `BLOCKER`; в `BackendError` не передаётся |
| `Check[]` по разделам | плоский список, раздел определяется по коду |
| `engineVersion: string`, `template`, `cover` | могут быть `null`; `template` и `cover` берутся из `settings` |
| `Snapshot.reason` | нет, в UI `null` |
| `ProfileMod` | дополнительно `versionId` |
| `activeId` | нет, хранится в `config/settings.json` |

## Поиск игры: `er-platform`

- `refresh(&db, Sources::system()?)` ищет и сохраняет установки, пропавшие помечает `missing`. `add_manual(&db, path)` добавляет папку или `eldenring.exe`. `discover` и `inspect` делают то же без БД, но блокируют поток.
- `Discovery::runners` и `prefixes` — кандидаты. Среду строит `runner.runtime(prefix)` после выбора пользователя, сохраняет `save_runtime`. Для Wine вручную — `wine_runner` и `wine_prefix`.
- `Discovery::assess(game, runtime)` возвращает состояние пары и причины. Замечания везде имеют тип `er_core::Error`, различать по `code`.
- `prefix_path` — папка с `drive_c` (для Proton `compatdata/<id>/pfx`), `runner_path` — скрипт `proton` или файл `wine`, `game_root` — папка с `eldenring.exe`.

## C04 — временная установка proxy

- Вход — `LaunchDialog.svelte` и `session/preflight.rs`. `mod_proxies` включает рецепты модов, свои DLL берутся из профиля. План приходит в `plan.proxy`, его хеш в поле `proxy` подтверждает запуск. Чужие DLL приходят в `plan.foreign_dlls`, согласие — хеш в `foreign_dlls` и `remember_foreign_dlls`.
- В `crates/er-launch/src/session/proxy.rs` описаны согласие и окружение. В `proxy/linux.rs` находятся проверка рецепта, публикация и восстановление. Журнал — `crates/er-storage/src/proxy.rs` и миграция 0009. Перед завершением любой сессии `Launcher::finish` проверяет журнал.
- Свои DLL — `crates/er-storage/src/own_proxy.rs` (миграция 0010, ревизии в `library/proxies`), команды `*_own_proxy` в `src-tauri/src/own_proxy.rs`, окна `OwnProxies.svelte` и `OwnProxyDialog.svelte`.
- Настройки плагина — `proxy_settings` (миграция 0011), сохранение в `Cleanup::accept`, постановка в `plan` и `stage`. Отчёт о папке игры — `Launcher::proxy_report`, выход без уборки — `Launcher::leave_files`, экран — `Recovery.svelte`.
- Прерывания — `proxy/linux/crash.rs`, проверки сессий — `tests/session/proxy.rs`, окно — `scenario_proxy` и `scenario_ownproxy` в gate.py. [Передача и сценарий](testing/C04.md).

## C02 — Wine

- При выходе игры `session/log.rs` очищает управляющие последовательности и распознаёт исключения Wine. В `src-tauri/src/play.rs` функция `parse_log` разбирает в том числе старые журналы. `get_session_log` с `summaryOnly` отдаёт сводку без массива строк. `ExitNotice.svelte` показывает её на главной и в окне журнала.

- `configure_wine` в commands.rs получает оба пути через системные диалоги, проверяет пару через `er_platform::check_wine` и возвращает ID среды. Выбор в мастере или на главной привязывает её к профилю. Список путей доступен в настройках.
- `RuntimeSelect.svelte`, `lib/runtimes.ts` и `src-tauri/src/proton.rs` выбирают и копируют префикс для ручной установки. В `wine_custom` наличие `steam_dir` выбирает скрипт Proton. См. [ADR 0006](adr/0006-proton.md).
- Список сред для установки собирают `runtimeChoices` в `lib/runtimes.ts` (окно) и `choices` в `src-tauri/src/proton.rs` (MCP, `overview`). **Правила отбора менять в обоих местах,** сверяет `runtimes_match_the_window`. `Core::require_ready` не даёт агенту поставить в профиль неподготовленную или неподходящую среду.
- `LaunchInput::plan` формирует аргументы Windows ME3 и WINEPREFIX либо STEAM_COMPAT_* для Proton. `session/preflight.rs` сверяет три хеша, `session/mod.rs` передаёт окружение дочернему процессу. Поиск сейва использует выбранный prefix. [Проверки](testing/C02.md).

## Сохранения: `er-launch::saves`

- `SaveManager::new(&workspace, &db, launcher.game_guard())` (или `with_sync_checker`). `GameGuard` отвечает `Running` и тогда, когда лаунчер ещё только запускает игру.
- `SaveLocation::from_runtime(&runtime, windows_appdata)` → `discover(&location)` возвращает кандидатов `SaveAccountCandidate` с обезличенным `account_ref`; выбор всегда явный, AppID не используется.
- `profile_isolation`, `backup`, `verify`, `list_backups`, `set_pin`, `plan_retention` → `apply_retention`, `restore_to_profile`, `copy_save_to_profile`, `orphaned_backups` (копии удалённых профилей; восстанавливать в другой профиль того же аккаунта). Установка должна быть из профиля, аккаунт — из копии, иначе `INSTALLATION_MISMATCH` и `ACCOUNT_MISMATCH`. Все отчёты и ошибки возвращают `er_core::Error` без сырых идентификаторов аккаунтов.

## Запуск: команды Tauri

Подключено в `play.rs`. Ниже — контракт `er-launch`, на который он опирается.

```rust
let launcher = Launcher::new(workspace.clone(), db.clone());     // один на приложение
let discovery = er_platform::refresh(&db, sources).await?;       // свежий перед проверкой и запуском
let request = LaunchRequest { profile_id, account_ref, confirm_first_copy, ..Default::default() };
let result = launcher.preflight(&discovery, &request).await?;    // checks и plan
let session = launcher.start(&discovery, &request, &mut |s| emit(s)).await?;
tokio::spawn(async move { session.wait(&mut |s| emit(s)).await });
```

| Команда | Вызов | Ответ |
|---|---|---|
| при старте приложения и `recover_session` | `launcher.recover(&mut observe)` | список `Recovered`; для `Active` запустить `session.wait` в фоне, для `Unresolved` показать ошибку и кнопку повтора |
| `preflight(request)` | `launcher.preflight` | `Preflight { checks, plan }`; запуск возможен, только если `plan` не `null` |
| `start_session(request)` | `launcher.start`, затем `wait` в фоне | `SessionRecord` из `session.record()`; ошибка — первая блокирующая причина |
| `get_session(id)`, история профиля | `db.session(id)`, `db.sessions(profile_id)` | `SessionRecord` |
| `close_session(id)`, `keep_session(id)` | `launcher.close_game`, `launcher.keep_game` | просит закрыть игру; останавливает отсчёт у зависшей. В `recovery_required` просьбу выполняет следующий `recover_session`. Отказы: `SESSION_NOT_RUNNING`, `CLOSE_UNPROVEN` (обычная игра через Steam), `CLOSE_STARTED` |
| `dismiss_session(id)` | `launcher.dismiss` | закрывает сессию без копии сейва; только после явного подтверждения |
| выбор аккаунта | `SaveManager::discover` | `account_ref` каждого кандидата |

- **События.** `observe` получает каждое записанное состояние: это `session/state`. Для `recovery_required` дополнительно слать `recovery/required`.
- **`LaunchRequest`** приходит из UI в camelCase: `profileId`, `accountRef`, `confirmFirstCopy`. `SessionRecord`, `Preflight` и `SessionPlan` сериализуются так же. В `Check` поля замечания лежат рядом с `actions`.
- **`actions`** — подсказка, какие кнопки показать: `confirm_first_copy`, `select_account`, `recover_session`, `install_engine` и другие, список в `Action`.
- **`plan` содержит локальные пути,** в отчёты его не вкладывать. `SessionRecord` и `logs/session-<id>.jsonl` путей и имени аккаунта не содержат.
- **`Session` держит блокировку установки.** Если значение отбросить, игра продолжит работать, сессию подхватит `recover`. При закрытии окна ничего завершать не нужно.
- **Ротацию копий** запуск не выполняет: предложить `plan_retention` после сессии должен UI.
- **Итоги сессии** (`errorCode`): `LAUNCHER_FAILED`, `GAME_NOT_STARTED`, `GAME_CRASHED`, `WINE_UNHANDLED_EXCEPTION`, `INTERRUPTED`, `DISMISSED`, при `completed` — `CLOSED_BY_LAUNCHER`, при `recovery_required` — `GAME_START_TIMEOUT`, `GAME_STATE_UNKNOWN`, `GAME_RUNNING_UNCONFIRMED`, `GAME_CLOSE_FAILED`, `LAUNCH_UNCONFIRMED` или код ошибки копирования сейва.

Команды — в `README.md`.

## O01

Подключено к приложению. Команды Tauri — в `commands.rs`, работа — в `src-tauri/src/overhaul.rs`, экраны — `BaseRow`, `BaseConflictDialog`, `BuildDialog`, `ModPurpose`. Ниже — контракт ядра и то, чем команда от него отличается.

| Команда | Ядро и данные для UI |
|---|---|
| `list_mods`, `classify_mod(modId, kind)` | `Storage::mods` возвращает `Mod.classification`. Для ручного выбора вызвать `Storage::classify_mod` с `Provenance { source: Evidence::User, basis }`. Автор и рецепт задаются доверенным источником в ядре. Подтверждённую основу нельзя понизить до обычного мода, окно предупреждает об этом. Мод из обычных профилей основой не станет: `MOD_IN_PROFILES` со списком. |
| `create_overhaul_profile(input)`: `name`, `installationId`, `runtimeId`, `modId`, `versionId` | Взять точную версию из `db.mod_versions(mod_id)`, вызвать `Profile::new_overhaul`, закрепить движок и вызвать `db.save_profile`. Без проверенной стратегии выбирать `ImportOnly`. Вернуть новый ID. Импорт B03 сам класс не определяет. Состав и приватные настройки берутся у профиля с той же версией. Если он удалён, `OVERHAUL_SOURCE_REQUIRED`: нужен повторный импорт источника. |
| `list_profiles`, `clone_profile`, `set_load_order`, `set_mod_enabled` | `db.profile_views()` добавляет `profileKind` и `overhaul: null \| { modId, versionId, launchStrategy }`. Для отдельной строки «Основа сборки» взять название и версию из библиотеки по обоим ID. В `mods` и порядок входят только редактируемые строки. `clone_profile` оставляет ту же основу. |
| `list_mods` → `versions[].addonTarget`, `set_addon_target(versionId, target)` | `db.addon_target` и `db.set_addon_target`. Окно передаёт `modId` и `versionIds`, основание ставит ядро. Пустой список версий или непроверенное условие не подтверждают совместимость. |
| `analyze_profile`, `preflight`, `start_session` | Предпросмотр через `db.analyze_profile`, затем повторная проверка при сохранении и запуске. Отображать все замечания. Для Overhaul `separateSave: false` означает отсутствие подтверждения, доступ к Vanilla закрыт. Не предлагать первое копирование сейва. |

- Виды профиля — `vanilla`, `modded_vanilla`, `overhaul`. Стратегии — `me3_managed`, `me2_managed_legacy`, `import_only`. Назначения модов перечислены в `er-core/src/model.rs` (`ContentKind`).
- При `OVERHAUL_BASE_CONFLICT` у ошибки есть `action: "create_separate_profile"`, у `Check` также есть `actions`. Любое добавление мода идёт через `app.addMod`: этот код открывает `BaseConflictDialog`, старый профиль не меняется. `compare_bases(profileId, versionId)` показывает общие файлы двух основ.
- `OVERHAUL_ADDON_INCOMPATIBLE` блокирует запуск. `OVERHAUL_ADDON_UNKNOWN` — предупреждение. Для непроверенного дополнения вне сборки запуск закрывает `OVERHAUL_ADDON_TEST_REQUIRED`. Отсутствие замечаний не доказывает совместимость.
- `OVERHAUL_SAVE_ISOLATION_UNVERIFIED` блокирует любой Overhaul в O01, `OVERHAUL_MANAGED_LAUNCH_UNSUPPORTED` дополнительно объясняет отказ для Legacy и Import Only. Включать Play только при наличии плана.
- Код и тесты — `crates/er-core/src/overhaul.rs`, `crates/er-storage/{src,tests}/overhaul.rs`, `crates/er-storage/migrations/0005_overhaul.sql`, `crates/er-launch/src/input.rs`, `crates/er-launch/tests/{profile_input,session}.rs`.

## O02

Подключено к приложению: `src-tauri/src/overhaul.rs`, мастер — `OverhaulDialog.svelte`, дерево — `SourceTree.svelte`, манифест и слои настроек — `ManifestView.svelte` и `SettingsLayers.svelte`. `Inspection` и `InstallPlan` живут в Rust по номеру источника. Путь, итоговый манифест, статус проверки и разрешение запуска из WebView не принимаются.

| Команда | Что делает |
|---|---|
| `pick_overhaul(folder)` | Системный диалог архива или папки, ответ — номер источника. |
| `inspect_overhaul(id)` | `managed::inspect` в `spawn_blocking`, ход в `task/progress`, отмена через `cancel_task`. Отдаёт хеш, размеры, исключённые программы, варианты автора, рецепты с этим хешем (`RecipeRegistry::by_hash`) и уже установленные версии. |
| `list_overhaul_folder(id, folder)` | Одна папка дерева: подпапки с размерами и файлы с подходящей ролью. |
| `review_overhaul(id, choice)` | `choice`: `recipe`, `modId`, `version`, `variant`. Релиз собирает ядро. Для нового мода берётся UUID источника, для версии существующего — его провайдер и ID, для рецепта — его точный релиз. |
| `plan_overhaul(id, request)` | Разметка, требования, настройки, установка и среда → манифест. Точный рецепт из окна не меняется: принимаются только `overrides`. Вызывать можно сколько угодно раз. |
| `confirm_overhaul(id, request)` | `InstallPlan::install`, затем запись рецепта. Сбой записи рецепта сборку не отменяет и приходит в `notices`. |
| `discard_overhaul(id)` | Закрывает мастер и удаляет временный снимок. |
| `get_overhaul(profileId)` | Манифест готовой сборки. `null` — основу назначили вручную. |

- **Копия `Inspection`** делит один снимок, поэтому ошибка или правка настроек не распаковывает источник заново. Перед `install` остальные копии нужно отпустить, иначе отказ.
- **После неудачной установки** источник осматривается ещё раз: `OVERHAUL_NOT_INSPECTED`.
- **Причины из `blockers`** превращает в замечания `explain()`. Версия игры, среда и ME3 сверяются с текущими настройками профиля, а не с теми, что были при создании.
- **Диагностика:** раздел `overhaul` есть только у профиля с основой. Изоляция сейва показана в «Сохранениях», дополнения — в «Зависимостях», две основы — в «Конфликтах».

`OVERHAUL_VARIANT_REQUIRED` требует выбора профиля. `OVERHAUL_CONFIG_CONFLICT` и `OVERHAUL_SETTING_CONFLICT` блокируют установку с этим выбором. `ARCHIVE_CHANGED` требует повторного осмотра. Для изменённого релиза `Lookup::Outdated` запрещает автоматическое применение. Даже при `configured` план установки может иметь `import_only`. Для Play по-прежнему требуется разрешающий результат `er_launch::prepare_launch`. На O02 у глобальной основы его нет.

Проверка мастера — `cargo test -p er-providers --test managed`. Входы находятся в `crates/er-providers/src/managed/{mod,plan,install,registry}.rs`, данные встроенного реестра в `recipes.json` рядом с ними.

### O02. Авторские профили и параметры

- `selected.me3` содержит прочитанные поля v1, в том числе `supports[].since`, параметры DLL и движка. Для путей использовать только `recipe.components[].relative_path`. В `ordered_components` нет отсутствующих DLL. Для обязательной отсутствующей DLL показывать `MOD_FILES_MISSING` и путь из `blockers`.
- Показывать `recipe.save_hint` с полями `file_name`, `extensions` и `evidence` как сведения источника. Это не подтверждённый save binding. Предупреждения `ME3_OPTION_UNSUPPORTED`, `AUTHOR_VERSION_UNCONFIRMED`, `GAME_PATCH_UNCONFIRMED` и `ENGINE_FEATURE_UNCONFIRMED` требуют отдельной проверки. В `requirements` разделены `game_versions` (PE), `game_patches` (патчи автора), `dlc`, `optional_dlc` и `engine_features`.
- `allowed_values` задаёт список допустимых значений существующего ключа, например `{"mod/sample.ini":{"ui.mode":["off","on"],"ui.scale":[1.25,1.5]}}`. Не менять тип ключа. Для `OVERHAUL_CONFIG_DRIFT` показать пути приватных конфигов из `Issue.files`. Не затирать их автоматически.
- Проверки после ADR 0002 и 0003 находятся в `crates/er-providers/tests/managed/author.rs`. Запускать командой `cargo test -p er-providers --test managed author::`.

## C01

Версии, снапшоты, откат, удаление из библиотеки, целостность и Mod Doctor. Команды и окна — в подразделе «C01 в приложении», таблица ниже описывает ядро под ними. `VersionPlan`, `RemovalPlan` и текст отчёта остаются на стороне Rust по одноразовым ID; не принимать из WebView произвольные пути или отредактированный профиль.

### C01 в приложении

Код: `src-tauri/src/versions.rs`, тесты `src-tauri/src/tests/versions.rs`, сценарий `e2e/gate.py versions`.

| Команда | Что делает |
|---|---|
| `plan_version_change(profileId, change)` | `change` — `{kind:"set", modId, versionId}` или `{kind:"rollback", snapshotId, modId}`. Для основы из мастера ядро само находит сборку с нужной версией, той же установкой, средой и ME3; если её нет — `OVERHAUL_BUILD_REQUIRED` |
| `apply_version_change(profileId, planId)` | снимок, запись и проверка запуска; возвращает замечания новой сборки |
| `verify_mod_version(versionId)` | `Integrity`: пропавшие, изменённые, посторонние файлы |
| `repair_mod_version(versionId, sourceId, managed)` | `sourceId` — осмотренный архив (`pick_archive`) или источник мастера (`pick_overhaul`). Другой источник — `REPAIR_SOURCE_MISMATCH` |
| `plan_snapshot_removal(profileId, snapshotId)` | `Profiles.svelte` → `RemoveSnapshotDialog.svelte` (функция `snapshotRemoval`). План содержит одноразовый `id`, `removable`, `blocker`, `freedVersions` и `freedBytes`. Признак `history[].current` не учитывает имя профиля. |
| `remove_snapshot(planId)` | `er_providers::remove_snapshot` удерживает блокировки импорта и установки. `Storage::commit_snapshot_removal` повторно проверяет план в транзакции. Возвращаются версии и размер по индексу файлов, при задержке уборки настроек ещё и `stuck`. Файлы версий удаляет только `remove_version`. |
| `plan_version_removal(versionId)` → `remove_mod_version(planId)` | ссылки, затем посторонние файлы; перед удалением папка сверяется ещё раз (`VERSION_FILES_CHANGED`). Ответ с замечанием `CLEANUP_STUCK` — версии уже нет, но папка не стёрлась |
| `list_leftovers`, `remove_leftover(id)` | застрявшие папки (`stuck`, каждый показ повторяет уборку) и отложенные копии (`damaged`, `config`) |
| `preview_report(profileId)` → `save_report(id)` | отчёт последней проверки; в файл попадает ровно показанный текст |

- Окно смены версии и отката одно: `app.changing = { profileId, change }` открывает `VersionDialog`. `set_profile_mod` другую версию больше не ставит (`VERSION_PLAN_REQUIRED`).
- **Ход сверки.** `Core::verifying(total, report, work)` шлёт `task/progress` с `stage: "verifying"`, `id` — профиль, версия или план. В интерфейсе достаточно передать `onprogress` из `Loader`.
- **Уборка.** `clean_staging` возвращает `Cleanup { finished, stuck }`: застрявшая папка не останавливает импорт и удаление других модов. `kept_copies` и `remove_kept` — в `er_storage::integrity`.
- `analyze_profile` использует `DiagnosticService`. Невыбранный аккаунт и незавершённую сессию показывает одной причиной, а не двумя.

### Ядро C01

| Операция | Ядро и данные для UI |
|---|---|
| `plan_version_change(profileId, change)` | `Launcher::plan_version_change(profile_id, change)` для `SetVersion { mod_id, version_id }`, `ManagedBase { source_profile }` или `Rollback { snapshot_id, mod_id }`. Возвращает `VersionPlan` (camelCase): `previous`, `proposed` (с зависимостями), `files` (`FileDiff`), `previousGame`, `game`, `previousEngine`, `engine`, `settingsChanged`, `checks`. Блокирующие проверки включают активную/незавершённую сессию, нечистую папку игры, конфликты, зависимости, несовместимые дополнения и целостность версий. |
| `apply_version_change(planId, request?)` | `Launcher::apply_version_change(&plan)` или `Launcher::apply_and_preflight(&plan, &discovery, &request)` (для проверки сразу после обновления). Атомарно создаёт снапшот прежнего профиля с `game_version`/`regulation_hash` и обновляет профиль. Полный откат сохраняет текущее имя профиля. Откат сейва не выполняется никогда — это отдельная команда `restore_backup`. При изменении профиля или игры с момента предпросмотра возвращает `PROFILE_CHANGED`. |
| `plan_version_removal(versionId)` | `Storage::plan_removal(version_id)` возвращает `RemovalPlan`: `modId`, `versionId`, списки ссылок `profiles`, `snapshots`, `sessions`. Удалять можно только при `plan.removable()` (все три списка пусты). |
| `remove_version(planId)` | `er_providers::remove_version(&workspace, &db, &plan)` удаляет запись из БД и папку версии через журнал в `staging/`. Не следует по симлинкам и ограничивает удаление папкой версии. После сбоя на любом шаге `er_providers::recover` при старте завершает операцию без полуудалённых версий. |
| `verify_mod_version(versionId)` | `er_providers::verify_version(&workspace, &db, version_id)` возвращает `Integrity { missing, changed, extra }`. Не следует по симлинкам и жёстким ссылкам. |
| `repair_mod_version(sourceId, layout / planId)` | Для обычного ZIP повторный `er_providers::import` того же архива с той же раскладкой сам обнаруживает повреждённую версию, сверяет индекс файлов, подменяет папку атомарно и уносит старую в `staging/damaged-*` (если нет активной сессии). Для управляемой основы O02 — явный `InstallPlan::repair(&db, version_id)` без изменения профилей и их приватных настроек. |
| `diagnose_profile(request)` | `DiagnosticService::new(&launcher).diagnose(&discovery, &request)` возвращает `DiagnosticReport`: единый список проверок раздела 10 (`GAME_NOT_FOUND`, `RUNTIME_UNSUPPORTED`, `PREFIX_NOT_FOUND`, `ENGINE_MISSING`, `MISSING_DEPENDENCY`, `REGULATION_VERSION_MISMATCH`, `PROXY_COLLISION`, `SAVE_ISOLATION_UNVERIFIED`, `RECOVERY_REQUIRED`, `GAME_START_TIMEOUT`, `EXTERNAL_CHANGE` и остальные проверки `preflight`) с `code`, `severity`, `message`, `fix` и `actions`. `checks()` — только для локального UI. |
| `export_diagnostic_report(reportId)` | `DiagnosticReport::export()` формирует JSON `{ schemaVersion: 1, os, arch, checks }` только из статических строк ядра и перечислений — без путей, аккаунтов, UUID, токенов, паролей и имён файлов. |

- `0008_snapshot_removal.sql` сохраняет сессии и `account_ref` через `ON DELETE SET NULL`, а среду запуска — в `launch_sessions.runtime_id`: по ней и установке `Core::last_account` решает, подставлять ли аккаунт. Триггеры защищают незавершённые сессии и копии безопасного режима. `er-providers/src/import.rs` при восстановлении проверяет журнал `staging/snapshot-<профиль>_<снимок>` и ссылки на слот настроек. Проверки — `er-storage/tests/migration.rs`, `er-providers/tests/leftovers.rs`, `src-tauri/src/tests/versions.rs`, `gate.py versions`.
- Миграция `0006_versions.sql` добавляет `profile_snapshots.game_version`, `profile_snapshots.regulation_hash` и служебную таблицу `base_transition` для атомарной смены версии той же основы внутри одной транзакции.
- Код и тесты — `crates/er-storage/{migrations/0006_versions.sql,src/versions.rs,src/integrity.rs,tests/migration.rs,tests/integrity.rs}`, `crates/er-providers/{src/import.rs,src/managed/install.rs,tests/import.rs,tests/managed.rs}`, `crates/er-launch/src/session/{versions.rs,diagnostics.rs,preflight.rs}`, `crates/er-launch/tests/session.rs`.

## C03 — архивы

Серверная часть готова в `crates/er-providers/src/archive/{mod,zip_fmt,sevenz_fmt}.rs` ([ADR 0004](adr/0004-archives-7z-rar.md)). `er_providers::preview`, `er_providers::import` и `er_providers::managed::inspect` принимают ZIP и 7z автоматически по сигнатуре содержимого (не по расширению), возвращают `ImportPreview.format` (`zip` | `seven_z`) и проверяют лимит памяти словаря/заголовка `Limits::max_memory` (по умолчанию 272 МиБ) до выделения памяти.

Подключено к приложению, см. следующий раздел.

- **Тесты `apps/desktop/src-tauri/src/tests/play.rs`**: при необходимости их тоже можно перевести на `Launcher::with_process_source` (как в `crates/er-launch/tests/session.rs`), чтобы они не падали с `GAME_STATE_UNKNOWN` при параллельно запущенной игре.

## C03 — зависимости и safe mode

Подключено к приложению: команды в `src-tauri/src/safe_mode.rs`, экран `SafeMode.svelte`, [проверки](testing/C03.md). Правила — в `er-core`, `er-storage`, `er-launch`.

### Зависимости

| Команда | Ядро и данные для UI |
|---|---|
| `resolve_dependencies(profileId)` | `db.resolve_dependencies(&profile)` → `DependencyPlan`: `steps`, `missing`, `conflicts`, `cycles`, `unknown`. Профиль можно передать ещё не сохранённый. Ничего не меняет. |
| `disable_impact(profileId, modId)` | `db.disable_impact(..)` → список `Issue`. Вызвать до `set_mod_enabled(false)` и до удаления мода из профиля, показать `modIds`. |
| `plan_version_removal(versionId)` | Поле `impact` — `db.removal_impact(..)`: кто в библиотеке останется без подходящей версии. |
| `add_dependency(versionId, item)`, `remove_dependency(versionId, item)` | `item`: `relation`, `modId`, `name`, `versionRange`. Своя связь определяется отношением и модом: повтор заменяет её. Связи автора и рецепта не меняются. `SAFE_MODE_ACTIVE`, если мод участвует в открытой проверке. |

- **Шаги** (`kind`): `enable {modId}`, `add {modId, versionId}`, `switch_version {modId, from, to}`, `install {name, modId, versionLabel, versionRange}`, `reorder {modIds}`. Каждый выполняется обычной командой по отдельному решению пользователя. `modIds` в `reorder` — полный порядок после остальных шагов, для `set_load_order`.
- **Списки замечаний** описывают то, что останется после шагов. Пустые списки не означают совместимость.
- **Новые коды**, все предупреждения: `DEPENDENCY_UNKNOWN`, `DEPENDENCY_CYCLE`, `LOAD_ORDER_VIOLATION`, `LOAD_ORDER_CYCLE`. Они приходят и в `preflight`, `analyze_profile`. В `section()` (`core.rs`) они отнесены к зависимостям. `DEPENDENTS_AFFECTED` и `DEPENDENTS_UNKNOWN` приходят только из двух команд выше.
- **`Dependency`** получил `version_range` (`>=1.2, <2`) и `conditions`: `mod_active {mod_id}`, `game_version {range}` (FILEVERSION игры), `unverified {text}`. Отношения `load_before` и `load_after`. В JSON пустые поля не выводятся.

### Safe mode

| Команда | Ядро и данные для UI |
|---|---|
| `start_safe_mode(profileId)` | `launcher.start_safe_mode(..)` → `SafeModeRun`: `id`, `sourceProfileId`, `copyProfileId`, `closing`, `step`, `outcome`, `trials`. Игру не запускает. |
| `list_safe_modes()` | `db.safe_mode_runs()` и поля для окна: `name`, `installationId`, `overhaul`, `mods` (порядок загрузки) и `launched` — шаг можно оценить (`db.safe_mode_launched`). После перезапуска поиск продолжается отсюда. |
| проверка и запуск шага | Обычные `preflight` и `start_session` с `profileId = copyProfileId`. Состав копии уже соответствует `step`. |
| `rate_safe_mode(id, verdict)` | `db.rate_safe_mode(..)`, `works` / `broken` / `unclear`. Только после завершённой сессии этого шага, иначе `SAFE_MODE_NOT_LAUNCHED`. |
| `set_safe_mode_group(id, modIds)` | `db.set_safe_mode_group(..)`: следующим шагом отключить группу. Зависящие от неё моды отключатся тоже, см. `step.disabled`. Пустой список возвращает обычный порядок. |
| `finish_safe_mode(id, leaveSave)` | `launcher.finish_safe_mode(..)`: и завершение, и отмена. `leaveSave: true` — только по явному решению после `SAFE_MODE_SAVE_UNAVAILABLE`. |

- **При старте приложения** `get_app_info` после `recover_sessions` вызывает `recover_safe_mode`: он заканчивает прерванную уборку и возвращает причины, если не смог.
- **`step.stage`:** `all_mods`, `no_mods`, `narrow`, `suspects_only`, `without_suspect`, `custom`. `step` равен `null`, когда поиск закончен.
- **`outcome.kind`:** `not_reproduced`, `not_in_mods`, `suspect {modId, dependencies}`, `undetermined {reason, suspects}`. `reason`: `combination`, `several_causes`, `unclear_answers`. `suspect` называть вероятной причиной, а `undetermined` — неопределённым результатом, а не списком виновников.
- **Тестовый сейв** начинается с копии сейва основного профиля, если он есть, иначе с `ER0000.sl2`. В плане появилось поле `copiesProfileSave` с именем файла. Согласие прежнее: `FIRST_COPY_CONFIRMATION` и `confirmFirstCopy`. Текст в словаре по этому коду говорит об обычном сейве: для копии показывать `message` из ядра.
- **`profile_views()` копию не показывает,** `profiles()` и `plan_version_removal` — показывают. Пока проверка открыта, она удерживает версии модов, установку и среду от удаления.
- **В интерфейсе** открытые проверки лежат в `app.safeModes`, адрес экрана — `#/doctor/<id проверки>`. `app.checkOf(profileId)` находит проверку по копии, `app.switchOff()` выключает мод через предупреждение о зависящих. `LaunchDialog` с `check` запускает копию.
- Проверка: `cargo test -p er-core` и `cargo test -p er-launch --test session safe_mode`.

## Импорт: 7z, папка, рецепт, правка сборки

| Команда | Что делает |
|---|---|
| `pick_archive(folder)`, `pick_overhaul(folder)` | Системный диалог. Фильтр показывает ZIP, 7z, RAR и `.001`, второй — все файлы: отказ с объяснением лучше невидимого файла (`ask_source` в `commands.rs`). |
| `inspect_archive(id)` | Архив или папка. `format`: `zip`, `seven_z`, `folder`. |
| `configure_overhaul(profileId, overrides)` | Все ваши значения готовой сборки сразу → `{ changed, kept }`. Отказы: `OVERHAUL_SETTING_CONFLICT`, `SETTING_INVALID`, `MOD_FILES_DAMAGED`, `PROFILE_IN_SESSION`. |
| `get_overhaul(profileId)` | Дополнительно `drift` — файлы настроек, изменённые вне Runekeeper. |
| `pick_recipe` → `save_recipe(id)` | Диалог и предпросмотр чужого рецепта, затем запись по одноразовому номеру. Отказы: `RECIPE_REJECTED`, `RECIPE_UNREADABLE`. |

- **Папка с несколькими модами.** `inspect_archive` возвращает `optional` (файлы, которые не ставятся без отметки) и `split` (моды с файлами и `loose` — файлы без хозяина; `null` — делить нечего). `preview_mods(id, mods, profileId)` проверяет, что каждый мод собирается, и возвращает пересечения. `install_mods(id, { mods, version, profileId })` ставит все или ни одного → `{ mods, profileError }`. Отказы: `LAYOUT_TWO_PACKAGES`, `LAYOUT_FILES_LEFT`, `LAYOUT_FILE_TWICE`, `MOD_FILES_DAMAGED`. Правила — `er-providers/src/split.rs`, установка — `import_mods` в `import.rs`, правки человека — `SplitDraft` в `src/lib/split.svelte.ts`, окно — `SplitEditor.svelte` и `OptionalFiles.svelte`. Тесты — `er-providers/tests/split.rs`.
- **Папка обычного мода** — ещё один вариант `Archive` (`er-providers/src/archive/folder_fmt.rs`): те же `validate_entries` и `extract_one`. Хеш папки совпадает с хешем мастера O02. `ModVersion.manifest.format` хранит вид источника, по нему «Восстановить» открывает нужный диалог.
- **Правка сборки** — `er_providers::managed::reconfigure` (`managed/configure.rs`). Конфиги собираются из библиотеки в новый слот `runtime-<хеш>`, профиль и снимок пишет `Storage::commit_version_change`. Прежний слот остаётся снимку. Изменённый вручную слот переносится в `changed-config-*`, а на его место публикуются исходные файлы снимка. `config_dir` и `config_drift` открыты для приложения.
- **Рецепт:** `src-tauri/src/recipes.rs`, окно `RecipeDialog.svelte`. Из мастера рецепт с тем же хешем сразу становится выбором, без повторной распаковки. `verification` из файла сбрасывается в `untested`.
- **Замки** `import.lock`, `lease` и `registry.lock` держит `FileLock` (`import.rs`): снимаются явно.
- **Коды с кнопкой «Выбрать распакованную папку»** — `t.errors.unpack` в `ru.ts`. `ARCHIVE_SELF_EXTRACTING` раньше был частью `ARCHIVE_UNSUPPORTED`.
- **Тесты:** `er-providers/tests/{import,archives,managed}.rs`, `src-tauri/src/tests/sources.rs`, `src/App.tauri.test.ts`, `e2e/gate.py import`.

## Закрытие игры

Правила и причины — в [DECISIONS](DECISIONS.md#закрытие-игры-2026-12-29).

- **Данные.** `SessionRecord.closing: null | { state, at }`, `state` — `hung`, `kept`, `requested`. Меняют только `Storage::request_close` и `Storage::move_close`.
- **Ход.** `Session::wait` каждый опрос читает просьбу (`read_closing`), `Closer::press` шлёт сигналы, цели — `Scan::ours` и `me3_left`, `watch_hang` ведёт отсчёт. Сроки — в `Timing`.
- **Принадлежность** — метка `SESSION_ENV`: ставит `spawn`, проверяет `process::in_session`. Без неё процесс только наблюдается. `Launcher::release` не даёт завершить сессию при живых процессах с меткой.
- **Сигнал** — `process::signal`: pidfd, сверка `ProcessStamp`, отправка.
- **Окно игры** — `window.rs`: отдельный поток, правило переходов в `Track::next`. Включает наблюдение `Launcher::allow_auto_close` из `get_app_info`; сервер MCP его не вызывает.
- **Интерфейс** — `SessionNotice.svelte`, над любым экраном. Демо: `?demo=session`, `?demo=hung`.
- **MCP** — `Action::CloseGame`, признак `human_only` в `mcp/plan.rs`.
- **Проверка.** `cargo test -p er-launch --test session close::`, `tests/play/mcp.rs`, `gate.py close` (около 130 с) и `gate.py hang` (около 135 с): сроки там настоящие.
- **Следующий шаг.** Проверить на настоящей игре: приходит ли по SIGTERM сохранение, видно ли её окно через `_NET_WM_PID` в контейнере Steam и срабатывает ли отсчёт при зависании.
