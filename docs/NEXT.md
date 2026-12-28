# Следующий шаг: A03

Безопасная часть готова. Повторить `cargo run --locked -p er-launch -- dry-run crates/er-launch/fixtures/steam.toml`.

Только с согласия владельца и после проверки резервной копии пройти [ручную проверку A03](testing/A03.md) с одним простым модом. Зафиксировать версии, отдельный сейв, хеш исходного сейва до и после и результат возврата в Vanilla в [матрице](testing/COMPATIBILITY.md). Пока согласия нет, реальный запуск заблокирован.

# Следующий срез: B06

B01–B05 готовы в ядре. Интерфейсы описаны в [карте проекта](agent-map.md).

- **B06, запуск** — команды `preflight`, `start_session`, `get_session`, `recover_session` поверх `er_launch::Launcher` (раздел «Запуск: команды Tauri» в [карте](agent-map.md)). `recover` вызвать при старте приложения.
- **B06, сохранения** — список копий, восстановление, предложение ротации, копии удалённых профилей (`orphaned_backups`).
- **B06, профили** — команды поверх `edit_profile`, `clone_profile`, `profile_views`, `analyze_profile`. Отличия от `types.ts` перечислены в [карте](agent-map.md).
- **Подключение B03 к приложению (B06)** — вызвать `er_providers::recover` при старте, затем команды `preview` и `import`.

Новые миграции — отдельными файлами. `0002` занята B04, `0003` и `0004` — B05.

Интерфейс готов на демо-данных раньше срока. Когда появятся команды B01–B05, их подключают в `apps/desktop/src/lib/api/index.ts` вместо `createMockBackend`; контракт — `types.ts` рядом. Новые экраны — по `docs/DESIGN.md`.

Профиль берёт установку из `er_platform::refresh` или `add_manual`, а среду — из `Runner::runtime` и `save_runtime` после выбора пользователя.
