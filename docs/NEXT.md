# Следующий шаг: A03

Безопасная часть готова. Повторить `cargo run --locked -p er-launch -- dry-run crates/er-launch/fixtures/steam.toml`.

Только с согласия владельца и после проверки резервной копии пройти [ручную проверку A03](testing/A03.md) с одним простым модом. Зафиксировать версии, отдельный сейв, хеш исходного сейва до и после и результат возврата в Vanilla в [матрице](testing/COMPATIBILITY.md). Пока согласия нет, реальный запуск заблокирован.

# Следующий срез: B05

B01–B04 готовы. Интерфейсы описаны в [карте проекта](agent-map.md).

- **B05** — lifecycle поверх `create_snapshot` → `prepare_launch` → `LaunchInput::plan`. Добавить preflight (файлы игры, `Discovery::assess`, сейв, активная сессия), запись `profile.me3`, lock и журнал. Vanilla сейчас отклоняет `check` в `crates/er-launch/src/input.rs`.
- **B06, профили** — команды поверх `edit_profile`, `clone_profile`, `profile_views`, `analyze_profile`. Отличия от `types.ts` перечислены в [карте](agent-map.md).
- **Подключение B03 к приложению (B06)** — вызвать `er_providers::recover` при старте, затем команды `preview` и `import`.

Новые миграции — отдельными файлами. `0002` занята B04, `0003` — B05.

Интерфейс готов на демо-данных раньше срока. Когда появятся команды B01–B05, их подключают в `apps/desktop/src/lib/api/index.ts` вместо `createMockBackend`; контракт — `types.ts` рядом. Новые экраны — по `docs/DESIGN.md`.

Профиль берёт установку из `er_platform::refresh` или `add_manual`, а среду — из `Runner::runtime` и `save_runtime` после выбора пользователя.

- **B05 (часть 2 — запуск)** — первая часть (`er_launch::saves::SaveManager` и миграция `0003_save_backups.sql`) готова. Во второй части реализовать план запуска, жизненный цикл, межпроцессную блокировку сессии, журнал и передать реальную реализацию `er_launch::saves::GameProcessChecker` в `SaveManager`. Миграции после B04/B05-saves начинать с `0004`.
